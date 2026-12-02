//! 根目录受限的 SFTP v3 文件系统处理器。
//!
//! 由 `russh-sftp` 服务端在 `subsystem sftp` 通道上驱动。所有路径先按
//! `/` 与 `\` 分段并折叠 `.`/`..`；`..` 不得越过根目录。

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use russh_sftp::protocol::{
    Attrs, Data, File as SftpFile, FileAttributes, Handle, Name, OpenFlags, Packet, SftpHandle,
    SftpString, Status, StatusCode, Version,
};
use russh_sftp::server::{Handler, StatusReply};

/// 单次 READ 的上限，避免客户端申请过大内存（协议侧默认 256 KiB）。
const MAX_READ: u32 = 256 * 1024;

enum OpenHandle {
    File(File),
    Dir { entries: Vec<SftpFile>, sent: bool },
}

pub struct SftpFsServer {
    root: PathBuf,
    handles: HashMap<Vec<u8>, OpenHandle>,
    next_id: u64,
}

impl SftpFsServer {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            handles: HashMap::new(),
            next_id: 1,
        }
    }

    /// 把协议路径拆成根内相对分量；越界返回 PermissionDenied。
    fn parts(path: &str) -> Result<Vec<String>, StatusReply> {
        let mut parts = Vec::new();
        for segment in path.split(['/', '\\']) {
            match segment {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Err(StatusCode::PermissionDenied
                            .with_message("path escapes sftp root"));
                    }
                }
                other => parts.push(other.to_string()),
            }
        }
        Ok(parts)
    }

    fn resolve(&self, path: &str) -> Result<PathBuf, StatusReply> {
        Ok(self.root.join(Self::parts(path)?.join("/")))
    }

    fn virtual_path(path: &str) -> Result<String, StatusReply> {
        let parts = Self::parts(path)?;
        if parts.is_empty() {
            Ok("/".to_string())
        } else {
            Ok(format!("/{}", parts.join("/")))
        }
    }

    fn insert(&mut self, handle: OpenHandle) -> SftpHandle {
        let id = self.next_id;
        self.next_id += 1;
        let bytes = id.to_be_bytes().to_vec();
        self.handles.insert(bytes.clone(), handle);
        SftpHandle::from(bytes.as_slice())
    }

    fn file_mut(&mut self, handle: &SftpHandle) -> Result<&mut File, StatusReply> {
        match self.handles.get_mut(handle.as_bytes()) {
            Some(OpenHandle::File(file)) => Ok(file),
            Some(OpenHandle::Dir { .. }) => {
                Err(StatusCode::Failure.with_message("handle is a directory"))
            }
            None => Err(StatusCode::Failure.with_message("invalid handle")),
        }
    }

    fn apply_attrs(path: &Path, attrs: &FileAttributes) -> Result<(), StatusReply> {
        if let Some(size) = attrs.size {
            let file = OpenOptions::new()
                .write(true)
                .open(path)
                .map_err(map_io)?;
            file.set_len(size).map_err(map_io)?;
        }
        if let Some(mode) = attrs.permissions {
            apply_permissions(path, mode)?;
        }
        Ok(())
    }
}

impl Handler for SftpFsServer {
    type Error = StatusReply;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported.into()
    }

    async fn init(
        &mut self,
        _version: u32,
        _extensions: HashMap<String, String>,
    ) -> Result<Version, Self::Error> {
        Ok(Version::new())
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, Self::Error> {
        let virtual_path = Self::virtual_path(&path)?;
        Ok(Name {
            id,
            files: vec![SftpFile::dummy(virtual_path)],
        })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let path = self.resolve(&path)?;
        let metadata = fs::metadata(path).map_err(map_io)?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&metadata),
        })
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let path = self.resolve(&path)?;
        let metadata = fs::symlink_metadata(path).map_err(map_io)?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&metadata),
        })
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, Self::Error> {
        let metadata = self.file_mut(&handle)?.metadata().map_err(map_io)?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&metadata),
        })
    }

    async fn setstat(
        &mut self,
        id: u32,
        path: SftpString,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        let path = self.resolve(&path)?;
        Self::apply_attrs(&path, &attrs)?;
        Ok(ok_status(id))
    }

    async fn fsetstat(
        &mut self,
        id: u32,
        handle: SftpHandle,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        let file = self.file_mut(&handle)?;
        if let Some(size) = attrs.size {
            file.set_len(size).map_err(map_io)?;
        }
        if let Some(mode) = attrs.permissions {
            apply_permissions_handle(file, mode)?;
        }
        Ok(ok_status(id))
    }

    async fn open(
        &mut self,
        id: u32,
        filename: SftpString,
        pflags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        let path = self.resolve(&filename)?;
        let options: OpenOptions = pflags.into();
        let file = options.open(path).map_err(map_io)?;
        let handle = self.insert(OpenHandle::File(file));
        Ok(Handle { id, handle })
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
        self.handles.remove(handle.as_bytes());
        Ok(ok_status(id))
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let file = self.file_mut(&handle)?;
        file.seek(SeekFrom::Start(offset)).map_err(map_io)?;
        let mut buf = vec![0u8; len.min(MAX_READ) as usize];
        let n = file.read(&mut buf).map_err(map_io)?;
        if n == 0 {
            return Err(StatusCode::Eof.with_message("EOF"));
        }
        buf.truncate(n);
        Ok(Data { id, data: buf })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        let file = self.file_mut(&handle)?;
        file.seek(SeekFrom::Start(offset)).map_err(map_io)?;
        file.write_all(&data).map_err(map_io)?;
        Ok(ok_status(id))
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, Self::Error> {
        let path = self.resolve(&path)?;
        let mut entries = Vec::new();
        for entry in fs::read_dir(path).map_err(map_io)? {
            let entry = entry.map_err(map_io)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let attrs = entry
                .metadata()
                .map(|meta| FileAttributes::from(&meta))
                .unwrap_or_default();
            entries.push(SftpFile::new(name, attrs));
        }
        entries.sort_by(|a, b| a.filename.cmp(&b.filename));
        let handle = self.insert(OpenHandle::Dir {
            entries,
            sent: false,
        });
        Ok(Handle { id, handle })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, Self::Error> {
        match self.handles.get_mut(handle.as_bytes()) {
            Some(OpenHandle::Dir { entries, sent }) => {
                if *sent {
                    return Err(StatusCode::Eof.with_message("EOF"));
                }
                *sent = true;
                Ok(Name {
                    id,
                    files: std::mem::take(entries),
                })
            }
            Some(OpenHandle::File(_)) => {
                Err(StatusCode::Failure.with_message("handle is not a directory"))
            }
            None => Err(StatusCode::Failure.with_message("invalid handle")),
        }
    }

    async fn remove(&mut self, id: u32, filename: SftpString) -> Result<Status, Self::Error> {
        fs::remove_file(self.resolve(&filename)?).map_err(map_io)?;
        Ok(ok_status(id))
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: SftpString,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        let path = self.resolve(&path)?;
        fs::create_dir(&path).map_err(map_io)?;
        if let Some(mode) = attrs.permissions {
            apply_permissions(&path, mode)?;
        }
        Ok(ok_status(id))
    }

    async fn rmdir(&mut self, id: u32, path: SftpString) -> Result<Status, Self::Error> {
        fs::remove_dir(self.resolve(&path)?).map_err(map_io)?;
        Ok(ok_status(id))
    }

    async fn rename(
        &mut self,
        id: u32,
        oldpath: SftpString,
        newpath: SftpString,
    ) -> Result<Status, Self::Error> {
        let from = self.resolve(&oldpath)?;
        let to = self.resolve(&newpath)?;
        if to.is_file() {
            // OpenSSH rename 覆盖已存在的同名文件；Windows 的 rename 不覆盖。
            fs::remove_file(&to).map_err(map_io)?;
        }
        fs::rename(from, to).map_err(map_io)?;
        Ok(ok_status(id))
    }

    async fn readlink(&mut self, id: u32, path: SftpString) -> Result<Name, Self::Error> {
        let target = fs::read_link(self.resolve(&path)?).map_err(map_io)?;
        Ok(Name {
            id,
            files: vec![SftpFile::dummy(target.to_string_lossy().into_owned())],
        })
    }

    async fn symlink(
        &mut self,
        _id: u32,
        _linkpath: SftpString,
        _targetpath: SftpString,
    ) -> Result<Status, Self::Error> {
        Err(StatusCode::OpUnsupported.into())
    }

    async fn extended(
        &mut self,
        _id: u32,
        _request: String,
        _data: Vec<u8>,
    ) -> Result<Packet, Self::Error> {
        Err(StatusCode::OpUnsupported.into())
    }
}

fn ok_status(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: "Ok".to_string(),
        language_tag: "en-US".to_string(),
    }
}

fn map_io(err: io::Error) -> StatusReply {
    let code = match err.kind() {
        ErrorKind::NotFound => StatusCode::NoSuchFile,
        ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
        _ => StatusCode::Failure,
    };
    code.with_message(err.to_string())
}

#[cfg(unix)]
fn apply_permissions(path: &Path, mode: u32) -> Result<(), StatusReply> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(map_io)
}

#[cfg(windows)]
fn apply_permissions(path: &Path, mode: u32) -> Result<(), StatusReply> {
    let mut perms = fs::metadata(path).map_err(map_io)?.permissions();
    perms.set_readonly(mode & 0o200 == 0);
    fs::set_permissions(path, perms).map_err(map_io)
}

#[cfg(unix)]
fn apply_permissions_handle(file: &File, mode: u32) -> Result<(), StatusReply> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(fs::Permissions::from_mode(mode))
        .map_err(map_io)
}

#[cfg(windows)]
fn apply_permissions_handle(file: &File, mode: u32) -> Result<(), StatusReply> {
    let mut perms = file.metadata().map_err(map_io)?.permissions();
    perms.set_readonly(mode & 0o200 == 0);
    file.set_permissions(perms).map_err(map_io)
}

#[cfg(test)]
mod tests {
    use super::SftpFsServer;
    use russh_sftp::server::Handler;
    use russh_sftp::protocol::{
        FileAttributes, OpenFlags, SftpHandle, StatusCode,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir() -> std::path::PathBuf {
        let n = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("comtool-sftp-fs-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[tokio::test]
    async fn realpath_and_listing_are_rooted() {
        let dir = temp_dir();
        std::fs::write(dir.join("hello.txt"), b"hi").unwrap();
        let mut fs = SftpFsServer::new(dir.clone());

        let name = fs.realpath(1, ".".into()).await.unwrap();
        assert_eq!(name.files[0].filename, "/");

        let h = fs.opendir(2, "/".into()).await.unwrap();
        let listing = fs.readdir(3, h.handle).await.unwrap();
        assert!(listing.files.iter().any(|f| f.filename == "hello.txt"));
        assert!(
            fs.readdir(4, SftpHandle::from(&[0u8; 8][..]))
                .await
                .is_err()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn write_read_rename_remove() {
        let dir = temp_dir();
        let mut fs = SftpFsServer::new(dir.clone());
        let h = fs
            .open(
                1,
                "/a.txt".into(),
                OpenFlags::CREATE | OpenFlags::WRITE,
                FileAttributes::default(),
            )
            .await
            .unwrap();
        fs.write(2, h.handle.clone(), 0, b"hello".to_vec())
            .await
            .unwrap();
        fs.close(3, h.handle).await.unwrap();

        let read = fs
            .open(
                4,
                "/a.txt".into(),
                OpenFlags::READ,
                FileAttributes::default(),
            )
            .await
            .unwrap();
        let data = fs.read(5, read.handle.clone(), 0, 1024).await.unwrap();
        assert_eq!(data.data, b"hello");

        assert!(fs.read(6, read.handle, 100, 1024).await.is_err()); // EOF
        fs.rename(7, "/a.txt".into(), "/b.txt".into()).await.unwrap();
        assert!(dir.join("b.txt").exists());
        fs.remove(8, "/b.txt".into()).await.unwrap();
        assert!(!dir.join("b.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn parent_segments_cannot_escape_root() {
        let dir = temp_dir();
        let mut fs = SftpFsServer::new(dir.clone());
        let err = fs
            .realpath(1, "../../etc/passwd".into())
            .await
            .unwrap_err();
        assert_eq!(err.status_code, StatusCode::PermissionDenied);
        assert!(fs.realpath(2, "/ok/../x".into()).await.is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn mkdir_rmdir_and_stat() {
        let dir = temp_dir();
        let mut fs = SftpFsServer::new(dir.clone());
        fs.mkdir(1, "/sub".into(), FileAttributes::default())
            .await
            .unwrap();
        let attrs = fs.stat(2, "/sub".into()).await.unwrap();
        assert!(attrs.attrs.is_dir());
        fs.rmdir(3, "/sub".into()).await.unwrap();
        assert!(!dir.join("sub").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

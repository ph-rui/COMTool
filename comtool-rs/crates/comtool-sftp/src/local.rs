//! 本机文件系统（对齐 C# `SystemLocalFileSystem`）。
//!
//! 列表不经排序，排序由面板负责；权限在 Unix 上取真实模式，在 Windows
//! 上按 C# 语义由只读标志映射为 444 或 644。

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use tokio::io::{AsyncRead, AsyncWrite};

use crate::entry::Entry;
use crate::fs::{FileSystem, FsError, FsResult};
use crate::permission::Permission;

/// 本机文件系统。
#[derive(Debug, Clone)]
pub struct LocalFileSystem {
    home: String,
}

impl LocalFileSystem {
    /// 用户主目录；无法确定时退回当前目录。
    pub fn new() -> Self {
        let home = std::env::var("USERPROFILE")
            .ok()
            .filter(|value| !value.is_empty())
            .or_else(|| std::env::var("HOME").ok().filter(|value| !value.is_empty()))
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            });
        Self { home }
    }

    /// 指定主目录（测试用）。
    pub fn with_home(home: impl Into<String>) -> Self {
        Self { home: home.into() }
    }

    pub fn home(&self) -> &str {
        &self.home
    }
}

impl Default for LocalFileSystem {
    fn default() -> Self {
        Self::new()
    }
}

fn map_error(path: &str, error: std::io::Error) -> FsError {
    match error.kind() {
        std::io::ErrorKind::NotFound => FsError::NotFound(format!("{path}: {error}")),
        std::io::ErrorKind::PermissionDenied => {
            FsError::PermissionDenied(format!("{path}: {error}"))
        }
        _ => FsError::Other(format!("{path}: {error}")),
    }
}

fn modified_seconds(metadata: &std::fs::Metadata) -> Option<i64> {
    let modified = metadata.modified().ok()?;
    match modified.duration_since(UNIX_EPOCH) {
        Ok(duration) => Some(duration.as_secs() as i64),
        Err(error) => Some(-(error.duration().as_secs() as i64)),
    }
}

#[cfg(unix)]
fn permission_of(_path: &Path, metadata: &std::fs::Metadata, _is_dir: bool) -> Permission {
    use std::os::unix::fs::PermissionsExt;
    Permission::from_octal(metadata.permissions().mode())
}

#[cfg(not(unix))]
fn permission_of(_path: &Path, metadata: &std::fs::Metadata, _is_dir: bool) -> Permission {
    Permission::from_octal(if metadata.permissions().readonly() {
        0o444
    } else {
        0o644
    })
}

#[async_trait::async_trait]
impl FileSystem for LocalFileSystem {
    fn home_directory(&self) -> String {
        self.home.clone()
    }

    async fn list(&self, path: &str) -> FsResult<Vec<Entry>> {
        let directory = PathBuf::from(path);
        let entries = std::fs::read_dir(&directory).map_err(|e| map_error(path, e))?;
        let mut result = Vec::new();
        for item in entries {
            let item = item.map_err(|e| map_error(path, e))?;
            let item_path = item.path();
            let link_meta =
                std::fs::symlink_metadata(&item_path).map_err(|e| map_error(path, e))?;
            let is_symlink = link_meta.file_type().is_symlink();
            let metadata = if is_symlink {
                std::fs::metadata(&item_path).unwrap_or_else(|_| link_meta.clone())
            } else {
                link_meta
            };
            let is_dir = metadata.is_dir();
            let name = item.file_name().to_string_lossy().to_string();
            result.push(Entry {
                path: item_path.to_string_lossy().to_string(),
                name,
                is_dir,
                is_symlink,
                size: if is_dir { 0 } else { metadata.len() },
                modified: modified_seconds(&metadata),
                permission: permission_of(&item_path, &metadata, is_dir),
                owner: String::new(),
                group: String::new(),
            });
        }
        Ok(result)
    }

    async fn open_read(&self, path: &str) -> FsResult<Box<dyn AsyncRead + Unpin + Send>> {
        let file = tokio::fs::File::open(path)
            .await
            .map_err(|e| map_error(path, e))?;
        Ok(Box::new(file))
    }

    async fn open_write(&self, path: &str) -> FsResult<Box<dyn AsyncWrite + Unpin + Send>> {
        let file = tokio::fs::File::create(path)
            .await
            .map_err(|e| map_error(path, e))?;
        Ok(Box::new(file))
    }

    async fn create_dir(&self, path: &str) -> FsResult<()> {
        std::fs::create_dir_all(path).map_err(|e| map_error(path, e))
    }

    async fn rename(&self, from: &str, to: &str) -> FsResult<()> {
        std::fs::rename(from, to).map_err(|e| map_error(from, e))
    }

    async fn delete_file(&self, path: &str) -> FsResult<()> {
        std::fs::remove_file(path).map_err(|e| map_error(path, e))
    }

    async fn delete_dir(&self, path: &str, recursive: bool) -> FsResult<()> {
        let result = if recursive {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_dir(path)
        };
        result.map_err(|e| map_error(path, e))
    }

    async fn set_permissions(&self, path: &str, mode: u32) -> FsResult<()> {
        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(map_error(path, error)),
        };
        let mut permissions = metadata.permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            permissions.set_mode(mode & 0o7777);
        }
        #[cfg(not(unix))]
        {
            permissions.set_readonly(mode & 0o200 == 0);
        }
        std::fs::set_permissions(path, permissions).map_err(|e| map_error(path, e))
    }

    async fn exists(&self, path: &str) -> FsResult<bool> {
        Ok(Path::new(path).exists())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("comtool-sftp-local-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[tokio::test]
    async fn list_read_write_rename_delete() {
        let root = temp_dir("crud");
        let fs = LocalFileSystem::with_home(root.to_string_lossy().to_string());
        let text = root.join("a.txt");
        let text_path = text.to_string_lossy().to_string();

        fs.create_dir(root.join("sub").to_string_lossy().as_ref())
            .await
            .unwrap();
        {
            use tokio::io::AsyncWriteExt;
            let mut file = fs.open_write(&text_path).await.unwrap();
            file.write_all(b"hello").await.unwrap();
            file.shutdown().await.unwrap();
        }

        let entries = fs.list(root.to_string_lossy().as_ref()).await.unwrap();
        let files: Vec<&Entry> = entries.iter().filter(|e| !e.is_dir).collect();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "a.txt");
        assert_eq!(files[0].size, 5);
        assert!(files[0].modified.is_some());
        assert!(entries.iter().any(|e| e.name == "sub" && e.is_dir));

        let renamed = root.join("b.txt");
        fs.rename(&text_path, renamed.to_string_lossy().as_ref())
            .await
            .unwrap();
        assert!(!fs.exists(&text_path).await.unwrap());
        assert!(fs.exists(renamed.to_string_lossy().as_ref()).await.unwrap());

        let mut contents = Vec::new();
        {
            use tokio::io::AsyncReadExt;
            let mut file = fs
                .open_read(renamed.to_string_lossy().as_ref())
                .await
                .unwrap();
            file.read_to_end(&mut contents).await.unwrap();
        }
        assert_eq!(contents, b"hello");

        fs.delete_file(renamed.to_string_lossy().as_ref())
            .await
            .unwrap();
        assert!(!fs.exists(renamed.to_string_lossy().as_ref()).await.unwrap());
        fs.delete_dir(root.to_string_lossy().as_ref(), true)
            .await
            .unwrap();
        assert!(!fs.exists(root.to_string_lossy().as_ref()).await.unwrap());
    }

    #[tokio::test]
    async fn missing_path_is_not_found() {
        let fs = LocalFileSystem::with_home("/");
        let error = fs.list("/definitely/not/here").await.unwrap_err();
        assert!(error.is_not_found(), "{error:?}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn permissions_round_trip_on_unix() {
        let root = temp_dir("perm");
        let fs = LocalFileSystem::with_home(root.to_string_lossy().to_string());
        let file = root.join("x.sh");
        std::fs::write(&file, b"#!/bin/sh\n").unwrap();

        fs.set_permissions(file.to_string_lossy().as_ref(), 0o600)
            .await
            .unwrap();
        let entries = fs.list(root.to_string_lossy().as_ref()).await.unwrap();
        let entry = entries.iter().find(|e| e.name == "x.sh").unwrap();
        assert_eq!(entry.permission.to_octal_text(), "600");

        // 不存在的路径不报错（对齐 C# SetPermissionsAsync）。
        fs.set_permissions("/definitely/not/here", 0o600)
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }
}

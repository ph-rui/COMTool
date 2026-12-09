//! 内存文件系统，用作单元测试的双端与 app 侧测试替身。
//!
//! 路径统一按 `/` 处理（输入中的 `\` 也折叠为 `/`），根为 `/`。

use std::collections::BTreeMap;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite};

use crate::entry::Entry;
use crate::fs::{FileSystem, FsError, FsResult};
use crate::permission::Permission;

#[derive(Debug, Clone)]
enum Node {
    File {
        data: Vec<u8>,
        permission: Permission,
        modified: Option<i64>,
    },
    Dir {
        permission: Permission,
        modified: Option<i64>,
    },
    Symlink {
        target: String,
        permission: Permission,
        modified: Option<i64>,
    },
}

impl Node {
    fn is_dir(&self) -> bool {
        matches!(self, Node::Dir { .. })
    }

    fn is_symlink(&self) -> bool {
        matches!(self, Node::Symlink { .. })
    }
}

type State = BTreeMap<String, Node>;

/// 内存文件系统；克隆共享同一份数据。
#[derive(Debug, Clone)]
pub struct MemoryFileSystem {
    state: Arc<Mutex<State>>,
}

impl Default for MemoryFileSystem {
    fn default() -> Self {
        Self::new()
    }
}

fn normalize(path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    if segments.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", segments.join("/"))
    }
}

fn parent_path(path: &str) -> Option<String> {
    if path == "/" || path.is_empty() {
        return None;
    }
    Some(match path.rfind('/') {
        Some(0) => "/".to_string(),
        Some(index) => path[..index].to_string(),
        None => "/".to_string(),
    })
}

fn not_found(path: &str) -> FsError {
    FsError::NotFound(format!("{path}: not found"))
}

impl MemoryFileSystem {
    pub fn new() -> Self {
        let mut state = State::new();
        state.insert(
            "/".to_string(),
            Node::Dir {
                permission: Permission::from_octal(0o755),
                modified: None,
            },
        );
        Self {
            state: Arc::new(Mutex::new(state)),
        }
    }

    /// 建好一组文件（自动补齐父目录）。
    pub fn with_files(files: &[(&str, &[u8])]) -> Self {
        let fs = Self::new();
        for (path, data) in files {
            fs.add_file(path, data);
        }
        fs
    }

    pub fn add_file(&self, path: &str, data: &[u8]) {
        let path = normalize(path);
        self.ensure_parents(&path);
        self.state.lock().unwrap().insert(
            path,
            Node::File {
                data: data.to_vec(),
                permission: Permission::from_octal(0o644),
                modified: Some(1_700_000_000),
            },
        );
    }

    pub fn add_dir(&self, path: &str) {
        let path = normalize(path);
        self.ensure_parents(&path);
        self.state.lock().unwrap().entry(path).or_insert(Node::Dir {
            permission: Permission::from_octal(0o755),
            modified: Some(1_700_000_000),
        });
    }

    /// 添加符号链接；`target_is_dir` 只影响列表展示的 `is_dir`。
    pub fn add_symlink(&self, path: &str, target: &str, target_is_dir: bool) {
        let _ = target_is_dir;
        let path = normalize(path);
        self.ensure_parents(&path);
        self.state.lock().unwrap().insert(
            path,
            Node::Symlink {
                target: normalize(target),
                permission: Permission::from_octal(0o777),
                modified: Some(1_700_000_000),
            },
        );
    }

    /// 所有普通文件的路径与内容（不跟随符号链接）。
    pub fn snapshot(&self) -> BTreeMap<String, Vec<u8>> {
        let state = self.state.lock().unwrap();
        state
            .iter()
            .filter_map(|(path, node)| match node {
                Node::File { data, .. } => Some((path.clone(), data.clone())),
                _ => None,
            })
            .collect()
    }

    pub fn node_count(&self) -> usize {
        self.state.lock().unwrap().len()
    }

    fn ensure_parents(&self, path: &str) {
        let mut state = self.state.lock().unwrap();
        let mut current = String::new();
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        for segment in segments.iter().rev().skip(1).rev() {
            current.push('/');
            current.push_str(segment);
            state.entry(current.clone()).or_insert(Node::Dir {
                permission: Permission::from_octal(0o755),
                modified: Some(1_700_000_000),
            });
        }
    }

    /// 解析符号链接（最多 8 跳）。
    fn resolve(&self, path: &str) -> Option<(String, Node)> {
        let state = self.state.lock().unwrap();
        let mut current = path.to_string();
        for _ in 0..8 {
            match state.get(&current) {
                Some(Node::Symlink { target, .. }) => current = target.clone(),
                Some(node) => return Some((current.clone(), node.clone())),
                None => return None,
            }
        }
        None
    }

    fn children_of(&self, directory: &str) -> Vec<(String, Node)> {
        let state = self.state.lock().unwrap();
        let prefix = if directory == "/" {
            "/".to_string()
        } else {
            format!("{directory}/")
        };
        state
            .iter()
            .filter_map(|(path, node)| {
                let rest = path.strip_prefix(&prefix)?;
                if rest.is_empty() || rest.contains('/') {
                    return None;
                }
                Some((path.clone(), node.clone()))
            })
            .collect()
    }
}

#[async_trait::async_trait]
impl FileSystem for MemoryFileSystem {
    fn home_directory(&self) -> String {
        "/".to_string()
    }

    async fn list(&self, path: &str) -> FsResult<Vec<Entry>> {
        let path = normalize(path);
        let Some((resolved, node)) = self.resolve(&path) else {
            return Err(not_found(&path));
        };
        if !node.is_dir() {
            return Err(not_found(&path));
        }

        let mut entries = Vec::new();
        for (child_path, child) in self.children_of(&resolved) {
            let name = child_path.rsplit('/').next().unwrap_or("").to_string();
            let (is_dir, size, permission, modified) = match &child {
                Node::File {
                    data,
                    permission,
                    modified,
                } => (false, data.len() as u64, *permission, *modified),
                Node::Dir {
                    permission,
                    modified,
                } => (true, 0, *permission, *modified),
                Node::Symlink {
                    permission,
                    modified,
                    ..
                } => (false, 0, *permission, *modified),
            };
            entries.push(Entry {
                name,
                path: child_path,
                is_dir,
                is_symlink: child.is_symlink(),
                size,
                modified,
                permission,
                owner: String::new(),
                group: String::new(),
            });
        }
        Ok(entries)
    }

    async fn open_read(&self, path: &str) -> FsResult<Box<dyn AsyncRead + Unpin + Send>> {
        let path = normalize(path);
        match self.resolve(&path) {
            Some((_, Node::File { data, .. })) => Ok(Box::new(io::Cursor::new(data))),
            Some(_) => Err(FsError::Other(format!("{path}: not a file"))),
            None => Err(not_found(&path)),
        }
    }

    async fn open_write(&self, path: &str) -> FsResult<Box<dyn AsyncWrite + Unpin + Send>> {
        let path = normalize(path);
        {
            let state = self.state.lock().unwrap();
            let parent = parent_path(&path).unwrap_or_else(|| "/".to_string());
            match state.get(&parent) {
                Some(node) if node.is_dir() => {}
                _ => return Err(not_found(&parent)),
            }
            if let Some(node) = state.get(&path)
                && node.is_dir()
            {
                return Err(FsError::Other(format!("{path}: is a directory")));
            }
        }
        Ok(Box::new(MemWriter {
            state: Arc::clone(&self.state),
            path,
            buffer: Vec::new(),
            committed: false,
        }))
    }

    async fn create_dir(&self, path: &str) -> FsResult<()> {
        self.add_dir(path);
        Ok(())
    }

    async fn rename(&self, from: &str, to: &str) -> FsResult<()> {
        let from = normalize(from);
        let to = normalize(to);
        let mut state = self.state.lock().unwrap();
        if !state.contains_key(&from) {
            return Err(not_found(&from));
        }
        let target_parent = parent_path(&to).unwrap_or_else(|| "/".to_string());
        match state.get(&target_parent) {
            Some(node) if node.is_dir() => {}
            _ => return Err(not_found(&target_parent)),
        }

        let moving: Vec<String> = state
            .keys()
            .filter(|key| *key == &from || key.starts_with(&format!("{from}/")))
            .cloned()
            .collect();
        let mut renamed = Vec::new();
        for key in moving {
            let node = state.remove(&key).unwrap();
            renamed.push((key.clone(), format!("{to}{}", &key[from.len()..]), node));
        }
        for (_, new_key, node) in renamed {
            state.insert(new_key, node);
        }
        Ok(())
    }

    async fn delete_file(&self, path: &str) -> FsResult<()> {
        let path = normalize(path);
        let mut state = self.state.lock().unwrap();
        match state.get(&path) {
            Some(node) if !node.is_dir() => {
                state.remove(&path);
                Ok(())
            }
            Some(_) => Err(FsError::Other(format!("{path}: is a directory"))),
            None => Err(not_found(&path)),
        }
    }

    async fn delete_dir(&self, path: &str, recursive: bool) -> FsResult<()> {
        let path = normalize(path);
        let mut state = self.state.lock().unwrap();
        match state.get(&path) {
            Some(node) if node.is_dir() => {}
            Some(_) => return Err(FsError::Other(format!("{path}: not a directory"))),
            None => return Err(not_found(&path)),
        }

        let prefix = if path == "/" {
            "/".to_string()
        } else {
            format!("{path}/")
        };
        let children: Vec<String> = state
            .keys()
            .filter(|key| key.starts_with(&prefix))
            .cloned()
            .collect();
        if !recursive && !children.is_empty() {
            return Err(FsError::Other(format!("{path}: directory not empty")));
        }
        for key in children {
            state.remove(&key);
        }
        state.remove(&path);
        Ok(())
    }

    async fn set_permissions(&self, path: &str, mode: u32) -> FsResult<()> {
        let path = normalize(path);
        let mut state = self.state.lock().unwrap();
        let Some(node) = state.get_mut(&path) else {
            return Ok(());
        };
        let permission = Permission::from_octal(mode);
        match node {
            Node::File { permission: p, .. }
            | Node::Dir { permission: p, .. }
            | Node::Symlink { permission: p, .. } => *p = permission,
        }
        Ok(())
    }

    async fn exists(&self, path: &str) -> FsResult<bool> {
        let path = normalize(path);
        Ok(self.state.lock().unwrap().contains_key(&path))
    }
}

struct MemWriter {
    state: Arc<Mutex<State>>,
    path: String,
    buffer: Vec<u8>,
    committed: bool,
}

impl MemWriter {
    fn commit(&mut self) {
        if self.committed {
            return;
        }
        let mut state = self.state.lock().unwrap();
        let permission = match state.get(&self.path) {
            Some(Node::File { permission, .. }) => *permission,
            _ => Permission::from_octal(0o644),
        };
        state.insert(
            self.path.clone(),
            Node::File {
                data: std::mem::take(&mut self.buffer),
                permission,
                modified: Some(1_700_000_000),
            },
        );
        self.committed = true;
    }
}

impl Drop for MemWriter {
    fn drop(&mut self) {
        self.commit();
    }
}

impl AsyncWrite for MemWriter {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.buffer.extend_from_slice(buf);
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.commit();
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.commit();
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    #[tokio::test]
    async fn lists_children_and_reads_back() {
        let fs = MemoryFileSystem::with_files(&[("/a/b.txt", b"hello"), ("/a/c/d.log", b"x")]);
        let entries = fs.list("/a").await.unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["b.txt", "c"]);
        let dir = entries.iter().find(|e| e.name == "c").unwrap();
        assert!(dir.is_dir);

        let mut data = Vec::new();
        fs.open_read("/a/b.txt")
            .await
            .unwrap()
            .read_to_end(&mut data)
            .await
            .unwrap();
        assert_eq!(data, b"hello");
    }

    #[tokio::test]
    async fn writes_and_truncates() {
        let fs = MemoryFileSystem::with_files(&[("/a.txt", b"old-content")]);
        {
            use tokio::io::AsyncWriteExt;
            let mut file = fs.open_write("/a.txt").await.unwrap();
            file.write_all(b"new").await.unwrap();
            file.flush().await.unwrap();
        }
        assert_eq!(fs.snapshot()["/a.txt"], b"new");
    }

    #[tokio::test]
    async fn rename_moves_subtree_and_delete_removes_it() {
        let fs = MemoryFileSystem::with_files(&[("/d/x.txt", b"x"), ("/d/s/y.txt", b"y")]);
        fs.rename("/d", "/e").await.unwrap();
        assert!(fs.exists("/e/s/y.txt").await.unwrap());
        assert!(!fs.exists("/d").await.unwrap());

        assert!(fs.delete_dir("/e", false).await.is_err());
        fs.delete_dir("/e", true).await.unwrap();
        assert!(!fs.exists("/e").await.unwrap());
    }

    #[tokio::test]
    async fn symlink_lists_as_link_and_resolves_when_read() {
        let fs = MemoryFileSystem::with_files(&[("/a/real.txt", b"data")]);
        fs.add_symlink("/a/link", "/a/real.txt", false);
        let entries = fs.list("/a").await.unwrap();
        let link = entries.iter().find(|e| e.name == "link").unwrap();
        assert!(link.is_symlink && !link.is_dir);

        let mut data = Vec::new();
        fs.open_read("/a/link")
            .await
            .unwrap()
            .read_to_end(&mut data)
            .await
            .unwrap();
        assert_eq!(data, b"data");
    }

    #[tokio::test]
    async fn listing_a_missing_path_is_not_found() {
        let fs = MemoryFileSystem::new();
        assert!(fs.list("/nope").await.unwrap_err().is_not_found());
        assert!(!fs.exists("/nope").await.unwrap());
    }
}

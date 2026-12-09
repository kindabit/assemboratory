//! 为客户端提供只读的服务端目录浏览能力。

use std::path::{Path, PathBuf};

use serde::Serialize;
use thiserror::Error;

use crate::System;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DirectoryEntry {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DirectoryListing {
    /// Windows 的虚拟根（盘符列表）没有实际路径，此时为 None。
    pub current_path: Option<String>,
    /// 请求上一级目录时回传的值。
    ///
    /// None 不总表示没有上一级：Windows 盘符根的上一级是没有实际路径的虚拟根，
    /// 此时 parent_path=None 且 can_go_up=true，客户端回传 None 即可返回盘符列表。
    /// 是否能继续向上必须根据 can_go_up 判断，不能根据 parent_path 判断。
    pub parent_path: Option<String>,
    /// Windows 盘符根可以返回虚拟根，因此为 true；虚拟根本身不能再向上，因此为 false。
    pub can_go_up: bool,
    pub directories: Vec<DirectoryEntry>,
}

impl System {
    /// 列出指定服务端目录的直接子目录；path=None 表示文件系统根。
    /// Windows 的文件系统根是展示全部可用盘符的虚拟根，其它平台从 / 开始。
    pub async fn list_server_directory(
        &self,
        path: Option<&str>,
    ) -> Result<DirectoryListing, ListServerDirectoryError> {
        if path.is_none() && cfg!(windows) {
            return list_windows_roots().await;
        }

        let path = path.unwrap_or("/");
        let path = Path::new(path);
        if !path.is_absolute() {
            return Err(ListServerDirectoryError::PathNotAbsolute {
                path: path.to_string_lossy().into_owned(),
            });
        }
        list_directory(path.to_path_buf()).await
    }
}

#[cfg(windows)]
async fn list_windows_roots() -> Result<DirectoryListing, ListServerDirectoryError> {
    let mut directories = Vec::new();
    for letter in b'A'..=b'Z' {
        let path = format!("{}:\\", char::from(letter));
        if tokio::fs::metadata(&path)
            .await
            .is_ok_and(|metadata| metadata.is_dir())
        {
            directories.push(DirectoryEntry {
                name: path.clone(),
                path,
            });
        }
    }
    Ok(DirectoryListing {
        current_path: None,
        parent_path: None,
        can_go_up: false,
        directories,
    })
}

#[cfg(not(windows))]
async fn list_windows_roots() -> Result<DirectoryListing, ListServerDirectoryError> {
    unreachable!("Windows drive roots are only listed on Windows")
}

async fn list_directory(path: PathBuf) -> Result<DirectoryListing, ListServerDirectoryError> {
    let display = path.to_string_lossy().into_owned();
    let metadata = tokio::fs::metadata(&path).await.map_err(|source| {
        ListServerDirectoryError::FailToInspectDirectory {
            path: display.clone(),
            source,
        }
    })?;
    if !metadata.is_dir() {
        return Err(ListServerDirectoryError::NotDirectory { path: display });
    }

    let mut reader = tokio::fs::read_dir(&path).await.map_err(|source| {
        ListServerDirectoryError::FailToReadDirectory {
            path: display.clone(),
            source,
        }
    })?;
    let mut directories = Vec::new();
    while let Some(entry) = reader.next_entry().await.map_err(|source| {
        ListServerDirectoryError::FailToReadDirectory {
            path: display.clone(),
            source,
        }
    })? {
        let entry_path = entry.path();
        if !tokio::fs::metadata(&entry_path)
            .await
            .is_ok_and(|metadata| metadata.is_dir())
        {
            continue;
        }
        let (Some(name), Some(path)) = (
            entry.file_name().to_str().map(str::to_owned),
            entry_path.to_str().map(str::to_owned),
        ) else {
            // JSON 接口使用 UTF-8 字符串，无法表示的服务端文件名不提供浏览入口。
            continue;
        };
        directories.push(DirectoryEntry { name, path });
    }
    directories.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.path.cmp(&right.path))
    });

    let parent_path = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| parent.to_string_lossy().into_owned());
    #[cfg(windows)]
    let can_go_up = true;
    #[cfg(not(windows))]
    let can_go_up = parent_path.is_some();
    Ok(DirectoryListing {
        current_path: path.to_str().map(str::to_owned),
        parent_path,
        can_go_up,
        directories,
    })
}

#[derive(Error, Debug)]
pub enum ListServerDirectoryError {
    #[error("directory path must be absolute: {path}")]
    PathNotAbsolute { path: String },
    #[error("failed to inspect directory {path}: {source}")]
    FailToInspectDirectory {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("path is not a directory: {path}")]
    NotDirectory { path: String },
    #[error("failed to read directory {path}: {source}")]
    FailToReadDirectory {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lists_only_direct_child_directories_in_case_insensitive_order() {
        let directory = tempfile::tempdir().unwrap();
        tokio::fs::create_dir(directory.path().join("beta"))
            .await
            .unwrap();
        tokio::fs::create_dir(directory.path().join("Alpha"))
            .await
            .unwrap();
        tokio::fs::create_dir(directory.path().join("Alpha/nested"))
            .await
            .unwrap();
        tokio::fs::write(directory.path().join("file.txt"), "content")
            .await
            .unwrap();
        let system = System::new("sqlite::memory:").await.unwrap();

        let listing = system
            .list_server_directory(directory.path().to_str())
            .await
            .unwrap();
        assert_eq!(listing.current_path.as_deref(), directory.path().to_str());
        assert!(listing.can_go_up);
        assert_eq!(listing.directories.len(), 2);
        assert_eq!(listing.directories[0].name, "Alpha");
        assert_eq!(listing.directories[1].name, "beta");
        assert!(
            !listing
                .directories
                .iter()
                .any(|entry| entry.name == "nested")
        );
    }

    #[tokio::test]
    async fn rejects_relative_paths_and_files() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("file.txt");
        tokio::fs::write(&file, "content").await.unwrap();
        let system = System::new("sqlite::memory:").await.unwrap();

        assert!(matches!(
            system.list_server_directory(Some("relative")).await,
            Err(ListServerDirectoryError::PathNotAbsolute { .. })
        ));
        assert!(matches!(
            system.list_server_directory(file.to_str()).await,
            Err(ListServerDirectoryError::NotDirectory { .. })
        ));
    }

    #[tokio::test]
    async fn none_starts_at_the_platform_root() {
        let system = System::new("sqlite::memory:").await.unwrap();
        let listing = system.list_server_directory(None).await.unwrap();
        #[cfg(windows)]
        assert_eq!(listing.current_path, None);
        #[cfg(not(windows))]
        assert_eq!(listing.current_path.as_deref(), Some("/"));
        assert!(!listing.can_go_up);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_drive_root_can_return_to_the_virtual_root() {
        let system = System::new("sqlite::memory:").await.unwrap();
        let roots = system.list_server_directory(None).await.unwrap();
        let Some(drive) = roots.directories.first() else {
            return;
        };

        let listing = system
            .list_server_directory(Some(&drive.path))
            .await
            .unwrap();
        assert_eq!(listing.current_path, Some(drive.path.clone()));
        assert_eq!(listing.parent_path, None);
        assert!(listing.can_go_up);
    }
}

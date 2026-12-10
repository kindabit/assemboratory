//! 为客户端提供服务端目录浏览与本地文本文件读写能力。

use std::{
    cmp::Ordering,
    path::{Path, PathBuf},
};

use serde::Serialize;
use sha2::Digest;
use thiserror::Error;

use crate::System;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DirectoryEntry {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
}

/// 文本文件内容及其基于原始字节计算的 SHA-256。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ServerFile {
    pub path: String,
    pub content: String,
    /// 64 个小写十六进制字符。
    pub hash: String,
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
    /// 与 directories 一样只包含直接子项，并按名称不区分大小写排序。
    pub files: Vec<FileEntry>,
}

impl System {
    /// 列出指定服务端目录的直接子目录和直接子文件；path=None 表示文件系统根。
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

    /// 读取服务端 UTF-8 文本文件。hash 基于文件原始字节计算。
    pub async fn read_server_file(&self, path: &str) -> Result<ServerFile, ReadServerFileError> {
        let file_path = Path::new(path);
        if !file_path.is_absolute() {
            return Err(ReadServerFileError::PathNotAbsolute {
                path: path.to_owned(),
            });
        }

        let file = read_file_data(file_path)
            .await
            .map_err(|error| ReadServerFileError::from_read_file_error(path, error))?;
        Ok(ServerFile {
            path: path.to_owned(),
            content: file.content,
            hash: file.hash,
        })
    }

    /// 保存服务端 UTF-8 文本文件；expected_hash 必须匹配文件当前原始字节的 hash。
    ///
    /// 内容会按平台规范化换行：Windows 写入 CRLF，其它平台写入 LF。
    pub async fn write_server_file(
        &self,
        path: &str,
        content: &str,
        expected_hash: &str,
    ) -> Result<ServerFile, WriteServerFileError> {
        let file_path = Path::new(path);
        if !file_path.is_absolute() {
            return Err(WriteServerFileError::PathNotAbsolute {
                path: path.to_owned(),
            });
        }

        let current = read_file_data(file_path)
            .await
            .map_err(|error| WriteServerFileError::from_read_file_error(path, error))?;
        if current.hash != expected_hash {
            return Err(WriteServerFileError::HashMismatch {
                path: path.to_owned(),
                expected_hash: expected_hash.to_owned(),
                actual_hash: current.hash,
            });
        }

        let content = normalize_line_endings(content);
        let hash = hash_bytes(content.as_bytes());
        tokio::fs::write(file_path, content.as_bytes())
            .await
            .map_err(|source| {
                if source.kind() == std::io::ErrorKind::NotFound {
                    WriteServerFileError::FileNotFound {
                        path: path.to_owned(),
                    }
                } else {
                    WriteServerFileError::FailToWriteFile {
                        path: path.to_owned(),
                        source,
                    }
                }
            })?;
        Ok(ServerFile {
            path: path.to_owned(),
            content,
            hash,
        })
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
        files: Vec::new(),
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
    let mut files = Vec::new();
    while let Some(entry) = reader.next_entry().await.map_err(|source| {
        ListServerDirectoryError::FailToReadDirectory {
            path: display.clone(),
            source,
        }
    })? {
        let entry_path = entry.path();
        // 沿用原有目录浏览行为跟随符号链接；失效或不可访问的条目不提供入口。
        let Ok(metadata) = tokio::fs::metadata(&entry_path).await else {
            continue;
        };
        if !metadata.is_dir() && !metadata.is_file() {
            continue;
        }
        let (Some(name), Some(path)) = (
            entry.file_name().to_str().map(str::to_owned),
            entry_path.to_str().map(str::to_owned),
        ) else {
            // JSON 接口使用 UTF-8 字符串，无法表示的服务端文件名不提供浏览入口。
            continue;
        };
        if metadata.is_dir() {
            directories.push(DirectoryEntry { name, path });
        } else {
            files.push(FileEntry { name, path });
        }
    }
    directories.sort_by(|left, right| {
        compare_entry_names(&left.name, &left.path, &right.name, &right.path)
    });
    files.sort_by(|left, right| {
        compare_entry_names(&left.name, &left.path, &right.name, &right.path)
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
        files,
    })
}

fn compare_entry_names(
    left_name: &str,
    left_path: &str,
    right_name: &str,
    right_path: &str,
) -> Ordering {
    left_name
        .to_lowercase()
        .cmp(&right_name.to_lowercase())
        .then_with(|| left_path.cmp(right_path))
}

/// 先把 CRLF 与孤立 CR 统一为 LF，再按目标平台决定是否写成 CRLF。
fn normalize_line_endings(content: &str) -> String {
    normalize_line_endings_for_platform(content, cfg!(windows))
}

fn normalize_line_endings_for_platform(content: &str, windows: bool) -> String {
    let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
    if windows {
        normalized.replace('\n', "\r\n")
    } else {
        normalized
    }
}

fn hash_bytes(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

struct FileData {
    content: String,
    hash: String,
}

enum ReadFileError {
    FileNotFound,
    NotFile,
    FailToInspect(std::io::Error),
    FailToRead(std::io::Error),
    InvalidUtf8,
}

async fn read_file_data(path: &Path) -> Result<FileData, ReadFileError> {
    let metadata = tokio::fs::metadata(path).await.map_err(|source| {
        if source.kind() == std::io::ErrorKind::NotFound {
            ReadFileError::FileNotFound
        } else {
            ReadFileError::FailToInspect(source)
        }
    })?;
    if !metadata.is_file() {
        return Err(ReadFileError::NotFile);
    }

    let bytes = tokio::fs::read(path).await.map_err(|source| {
        if source.kind() == std::io::ErrorKind::NotFound {
            ReadFileError::FileNotFound
        } else {
            ReadFileError::FailToRead(source)
        }
    })?;
    let content = String::from_utf8(bytes).map_err(|_| ReadFileError::InvalidUtf8)?;
    let hash = hash_bytes(content.as_bytes());
    Ok(FileData { content, hash })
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

#[derive(Error, Debug)]
pub enum ReadServerFileError {
    #[error("file path must be absolute: {path}")]
    PathNotAbsolute { path: String },
    #[error("file not found: {path}")]
    FileNotFound { path: String },
    #[error("path is not a file: {path}")]
    NotFile { path: String },
    #[error("failed to inspect file {path}: {source}")]
    FailToInspectFile {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to read file {path}: {source}")]
    FailToReadFile {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("file is not valid UTF-8: {path}")]
    InvalidUtf8 { path: String },
}

impl ReadServerFileError {
    fn from_read_file_error(path: &str, error: ReadFileError) -> Self {
        match error {
            ReadFileError::FileNotFound => Self::FileNotFound {
                path: path.to_owned(),
            },
            ReadFileError::NotFile => Self::NotFile {
                path: path.to_owned(),
            },
            ReadFileError::FailToInspect(source) => Self::FailToInspectFile {
                path: path.to_owned(),
                source,
            },
            ReadFileError::FailToRead(source) => Self::FailToReadFile {
                path: path.to_owned(),
                source,
            },
            ReadFileError::InvalidUtf8 => Self::InvalidUtf8 {
                path: path.to_owned(),
            },
        }
    }
}

#[derive(Error, Debug)]
pub enum WriteServerFileError {
    #[error("file path must be absolute: {path}")]
    PathNotAbsolute { path: String },
    #[error("file not found: {path}")]
    FileNotFound { path: String },
    #[error("path is not a file: {path}")]
    NotFile { path: String },
    #[error("failed to inspect file {path}: {source}")]
    FailToInspectFile {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to read file {path}: {source}")]
    FailToReadFile {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("file is not valid UTF-8: {path}")]
    InvalidUtf8 { path: String },
    #[error("file changed before save: {path} (expected {expected_hash}, got {actual_hash})")]
    HashMismatch {
        path: String,
        expected_hash: String,
        actual_hash: String,
    },
    #[error("failed to write file {path}: {source}")]
    FailToWriteFile {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

impl WriteServerFileError {
    fn from_read_file_error(path: &str, error: ReadFileError) -> Self {
        match error {
            ReadFileError::FileNotFound => Self::FileNotFound {
                path: path.to_owned(),
            },
            ReadFileError::NotFile => Self::NotFile {
                path: path.to_owned(),
            },
            ReadFileError::FailToInspect(source) => Self::FailToInspectFile {
                path: path.to_owned(),
                source,
            },
            ReadFileError::FailToRead(source) => Self::FailToReadFile {
                path: path.to_owned(),
                source,
            },
            ReadFileError::InvalidUtf8 => Self::InvalidUtf8 {
                path: path.to_owned(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lists_only_direct_child_directories_and_files_in_case_insensitive_order() {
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
        tokio::fs::write(directory.path().join("Zeta.md"), "z")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join("alpha.txt"), "a")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join("Beta.log"), "b")
            .await
            .unwrap();
        tokio::fs::create_dir(directory.path().join("Alpha/inner.txt"))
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

        let names: Vec<_> = listing
            .files
            .iter()
            .map(|file| file.name.as_str())
            .collect();
        assert_eq!(names, ["alpha.txt", "Beta.log", "file.txt", "Zeta.md"]);
        assert!(!listing.files.iter().any(|file| file.name == "inner.txt"));
        assert_eq!(
            listing.files[0].path,
            directory.path().join("alpha.txt").to_str().unwrap()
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
        assert!(roots.files.is_empty());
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

    #[tokio::test]
    async fn reads_utf8_file_with_stable_hash() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("hello.txt");
        tokio::fs::write(&file, "hello").await.unwrap();
        let system = System::new("sqlite::memory:").await.unwrap();

        let first = system
            .read_server_file(file.to_str().unwrap())
            .await
            .unwrap();
        let second = system
            .read_server_file(file.to_str().unwrap())
            .await
            .unwrap();
        assert_eq!(first.path, file.to_str().unwrap());
        assert_eq!(first.content, "hello");
        assert_eq!(
            first.hash,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        assert_eq!(first.hash.len(), 64);
        assert_eq!(first, second);
    }

    #[tokio::test]
    async fn rejects_invalid_utf8_when_reading_and_writing() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("binary.txt");
        tokio::fs::write(&file, [0xff, 0xfe, 0x00]).await.unwrap();
        let system = System::new("sqlite::memory:").await.unwrap();

        assert!(matches!(
            system.read_server_file(file.to_str().unwrap()).await,
            Err(ReadServerFileError::InvalidUtf8 { .. })
        ));
        assert!(matches!(
            system
                .write_server_file(file.to_str().unwrap(), "text", "hash")
                .await,
            Err(WriteServerFileError::InvalidUtf8 { .. })
        ));
        assert_eq!(tokio::fs::read(&file).await.unwrap(), [0xff, 0xfe, 0x00]);
    }

    #[tokio::test]
    async fn writes_with_matching_hash_and_platform_line_endings() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("note.txt");
        tokio::fs::write(&file, "original").await.unwrap();
        let system = System::new("sqlite::memory:").await.unwrap();

        let current = system
            .read_server_file(file.to_str().unwrap())
            .await
            .unwrap();
        let saved = system
            .write_server_file(file.to_str().unwrap(), "one\r\ntwo\rthree\n", &current.hash)
            .await
            .unwrap();

        let expected = if cfg!(windows) {
            "one\r\ntwo\r\nthree\r\n"
        } else {
            "one\ntwo\nthree\n"
        };
        assert_eq!(saved.content, expected);
        assert_eq!(saved.hash, hash_bytes(expected.as_bytes()));
        assert_eq!(saved.hash.len(), 64);
        assert_eq!(tokio::fs::read_to_string(&file).await.unwrap(), expected);
        assert_eq!(
            system
                .read_server_file(file.to_str().unwrap())
                .await
                .unwrap(),
            saved
        );
    }

    #[tokio::test]
    async fn rejects_hash_mismatch_without_modifying_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("note.txt");
        tokio::fs::write(&file, "original").await.unwrap();
        let system = System::new("sqlite::memory:").await.unwrap();

        let error = system
            .write_server_file(file.to_str().unwrap(), "replacement", "wrong-hash")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            WriteServerFileError::HashMismatch {
                ref expected_hash,
                ref actual_hash,
                ..
            } if expected_hash == "wrong-hash" && actual_hash.len() == 64
        ));
        assert_eq!(tokio::fs::read_to_string(&file).await.unwrap(), "original");
    }

    #[tokio::test]
    async fn rejects_relative_missing_and_non_file_paths() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing.txt");
        let system = System::new("sqlite::memory:").await.unwrap();

        assert!(matches!(
            system.read_server_file("relative.txt").await,
            Err(ReadServerFileError::PathNotAbsolute { .. })
        ));
        assert!(matches!(
            system.read_server_file(missing.to_str().unwrap()).await,
            Err(ReadServerFileError::FileNotFound { .. })
        ));
        assert!(matches!(
            system
                .read_server_file(directory.path().to_str().unwrap())
                .await,
            Err(ReadServerFileError::NotFile { .. })
        ));

        assert!(matches!(
            system
                .write_server_file("relative.txt", "text", "hash")
                .await,
            Err(WriteServerFileError::PathNotAbsolute { .. })
        ));
        assert!(matches!(
            system
                .write_server_file(missing.to_str().unwrap(), "text", "hash")
                .await,
            Err(WriteServerFileError::FileNotFound { .. })
        ));
        assert!(matches!(
            system
                .write_server_file(directory.path().to_str().unwrap(), "text", "hash")
                .await,
            Err(WriteServerFileError::NotFile { .. })
        ));
    }

    #[test]
    fn normalizes_line_endings_for_both_platforms() {
        assert_eq!(
            normalize_line_endings_for_platform("one\r\ntwo\rthree\nfour", false),
            "one\ntwo\nthree\nfour"
        );
        assert_eq!(
            normalize_line_endings_for_platform("one\r\ntwo\rthree\nfour", true),
            "one\r\ntwo\r\nthree\r\nfour"
        );
        assert_eq!(
            normalize_line_endings_for_platform("broken\r\r\nend", true),
            "broken\r\n\r\nend"
        );
        assert!(!normalize_line_endings_for_platform("\r\r\n", true).contains("\r\r\n"));
    }
}

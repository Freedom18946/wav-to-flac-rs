use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use super::process::Deadline;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Identity(u64, u64);

#[cfg(unix)]
pub(crate) fn identity(path: &Path) -> io::Result<Identity> {
    use std::os::unix::fs::MetadataExt;

    let metadata = fs::symlink_metadata(path)?;
    Ok(Identity(metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
pub(crate) fn identity(path: &Path) -> io::Result<Identity> {
    let handle = winapi_util::Handle::from_path_any(path)?;
    let info = winapi_util::file::information(&handle)?;
    Ok(Identity(info.volume_serial_number(), info.file_index()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub(crate) id: Identity,
    len: u64,
    modified: SystemTime,
}

pub(crate) fn stamp(path: &Path) -> io::Result<Stamp> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::other("路径不是普通文件"));
    }
    Ok(Stamp {
        id: identity(path)?,
        len: metadata.len(),
        modified: metadata.modified()?,
    })
}

pub(crate) fn fingerprint(path: &Path, deadline: Deadline) -> io::Result<(Stamp, String)> {
    let before = stamp(path)?;
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        deadline.check()?;
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    if stamp(path)? != before {
        return Err(io::Error::other("文件在读取期间发生变化"));
    }
    Ok((before, format!("{:x}", hasher.finalize())))
}

pub(crate) fn resolved(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let name = absolute
        .file_name()
        .ok_or_else(|| io::Error::other("路径缺少文件名"))?;
    let parent = absolute
        .parent()
        .ok_or_else(|| io::Error::other("路径缺少父目录"))?;
    Ok(parent.canonicalize()?.join(name))
}

pub(crate) fn prospective(path: &Path) -> io::Result<(PathBuf, PathBuf)> {
    let absolute = std::path::absolute(path)?;
    let name = absolute
        .file_name()
        .ok_or_else(|| io::Error::other("路径缺少文件名"))?;
    let parent = absolute
        .parent()
        .ok_or_else(|| io::Error::other("路径缺少父目录"))?;
    for ancestor in parent.ancestors() {
        match ancestor.canonicalize() {
            Ok(directory) => {
                let suffix = parent.strip_prefix(ancestor).expect("路径包含祖先组件");
                if suffix
                    .components()
                    .any(|part| !matches!(part, std::path::Component::Normal(_)))
                {
                    return Err(io::Error::other("无法解析报告父目录"));
                }
                if !directory.is_dir() {
                    return Err(io::Error::other("报告父路径不是目录"));
                }
                return Ok((directory.join(suffix).join(name), directory));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::other("未找到报告的父目录"))
}

pub(crate) mod report_path {
    use super::{Path, PathBuf};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum Encoded<'a> {
        Text(std::borrow::Cow<'a, str>),
        Unix { unix_bytes: Vec<u8> },
        Windows { windows_wide: Vec<u16> },
    }

    fn encode(path: &Path) -> Encoded<'_> {
        if let Some(text) = path.to_str() {
            return Encoded::Text(text.into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Encoded::Unix {
                unix_bytes: path.as_os_str().as_bytes().to_vec(),
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            Encoded::Windows {
                windows_wide: path.as_os_str().encode_wide().collect(),
            }
        }
    }

    pub(crate) fn serialize<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
        encode(path).serialize(serializer)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<PathBuf, D::Error> {
        match Encoded::deserialize(deserializer)? {
            Encoded::Text(text) => Ok(text.as_ref().into()),
            #[cfg(unix)]
            Encoded::Unix { unix_bytes } => {
                use std::os::unix::ffi::OsStringExt;
                Ok(std::ffi::OsString::from_vec(unix_bytes).into())
            }
            #[cfg(windows)]
            Encoded::Windows { windows_wide } => {
                use std::os::windows::ffi::OsStringExt;
                Ok(std::ffi::OsString::from_wide(&windows_wide).into())
            }
            _ => Err(serde::de::Error::custom("报告路径编码不适用于当前平台")),
        }
    }

    pub(crate) fn csv(path: &Path) -> String {
        match encode(path) {
            Encoded::Text(text) => text.into_owned(),
            encoded => serde_json::to_string(&encoded).expect("原生路径编码可序列化"),
        }
    }
}

pub(crate) fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(windows)]
    let _ = path;
    Ok(())
}

pub(crate) fn staging_directory(parent: &Path, prefix: &str) -> io::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(prefix);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.tempdir_in(parent)
}

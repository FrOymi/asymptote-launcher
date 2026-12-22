//! Небольшие JSON-файлы лаунчера (настройки, описания сборок): чтение и надёжная запись.

use std::path::Path;

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::error::{IoContext, Result};

/// `None`, если файла нет. Испорченный файл переименовывается в `*.broken` (чтобы его можно было
/// восстановить руками), и тоже возвращается `None`: лаунчер обязан запуститься в любом случае.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).at(path),
    };
    match serde_json::from_slice(&bytes) {
        Ok(value) => Ok(Some(value)),
        Err(err) => {
            tracing::warn!(file = %path.display(), %err, "corrupted file, starting from scratch");
            let _ = std::fs::rename(path, path.with_extension("broken"));
            Ok(None)
        }
    }
}

/// Пишет рядом во временный файл и переименовывает: выключение питания не оставит половину файла.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).at(parent)?;
    }
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, serde_json::to_vec_pretty(value)?).at(&temp)?;
    std::fs::rename(&temp, path).at(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("x.json");
        assert_eq!(read_json::<Vec<u32>>(&path).unwrap(), None);
        write_json(&path, &vec![1, 2]).unwrap();
        write_json(&path, &vec![3]).unwrap(); // перезапись существующего
        assert_eq!(read_json::<Vec<u32>>(&path).unwrap(), Some(vec![3]));

        std::fs::write(&path, b"{oops").unwrap();
        assert_eq!(read_json::<Vec<u32>>(&path).unwrap(), None);
        assert!(path.with_extension("broken").exists());
    }
}

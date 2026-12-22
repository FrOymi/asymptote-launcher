//! Распаковка нативных библиотек старого формата (LWJGL 2 и т.п.) в `versions/<id>/natives`.
//! Это бывший закомментированный `unzipping_natives` из прототипа.

use std::fs::{self, File};
use std::io;
use std::path::Path;

use zip::ZipArchive;

use crate::error::{IoContext, Result};

/// Распаковывает всё из `jar`, кроме папок и путей, начинающихся с одного из `exclude`
/// (в манифесте это `extract.exclude`, обычно `META-INF/`).
pub fn extract_natives(jar: &Path, out_dir: &Path, exclude: &[String]) -> Result<()> {
    let mut archive = ZipArchive::new(File::open(jar).at(jar)?)?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        // enclosed_name отсекает записи вида `../../x` (защита от zip-slip).
        let Some(relative) = entry.enclosed_name() else {
            continue;
        };
        let relative_str = relative.to_string_lossy().replace('\\', "/");
        if exclude.iter().any(|prefix| relative_str.starts_with(prefix.as_str())) {
            continue;
        }

        let target = out_dir.join(&relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).at(parent)?;
        }
        // Уже распаковано с тем же размером — не трогаем (файл может быть занят запущенной игрой).
        if fs::metadata(&target).is_ok_and(|m| m.len() == entry.size()) {
            continue;
        }

        let mut out = File::create(&target).at(&target)?;
        io::copy(&mut entry, &mut out).at(&target)?;
        tracing::debug!(file = %relative_str, "native extracted");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
        let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, data) in files {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn extracts_files_and_honours_exclude() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("natives.jar");
        make_zip(&jar, &[("lwjgl.dll", b"dll"), ("sub/openal.dll", b"al"), ("META-INF/MANIFEST.MF", b"mf")]);

        let out = dir.path().join("out");
        extract_natives(&jar, &out, &["META-INF/".to_string()]).unwrap();

        assert_eq!(fs::read(out.join("lwjgl.dll")).unwrap(), b"dll");
        assert_eq!(fs::read(out.join("sub").join("openal.dll")).unwrap(), b"al");
        assert!(!out.join("META-INF").exists());

        // повторный запуск безопасен
        extract_natives(&jar, &out, &["META-INF/".to_string()]).unwrap();
    }

    #[test]
    fn zip_slip_entries_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("evil.jar");
        make_zip(&jar, &[("../evil.dll", b"x"), ("ok.dll", b"y")]);

        let out = dir.path().join("out");
        extract_natives(&jar, &out, &[]).unwrap();
        assert!(out.join("ok.dll").exists());
        assert!(!dir.path().join("evil.dll").exists());
    }
}

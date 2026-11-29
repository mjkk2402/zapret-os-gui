use reqwest::blocking::Client;
use serde::Deserialize;
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};
use zip::ZipArchive;

const RELEASES_API: &str =
    "https://api.github.com/repos/Flowseal/zapret-discord-youtube/releases/latest";

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    name: Option<String>,
    assets: Vec<Asset>,
}
#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

pub fn release_download(root: &Path) -> Result<(String, Vec<u8>), String> {
    let client = Client::builder()
        .user_agent("ZapretControl/0.1")
        .build()
        .map_err(|e| e.to_string())?;
    let release: Release = client
        .get(RELEASES_API)
        .send()
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .map_err(|e| e.to_string())?;
    let asset = release
        .assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with(".zip"))
        .ok_or_else(|| "В последнем релизе не найден ZIP-архив".to_string())?;
    let bytes = client
        .get(&asset.browser_download_url)
        .send()
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .bytes()
        .map_err(|e| e.to_string())?
        .to_vec();
    let version = if release.tag_name.is_empty() {
        release.name.unwrap_or_else(|| "unknown".into())
    } else {
        release.tag_name
    };
    let _ = root;
    Ok((version, bytes))
}

pub fn extract_archive(bytes: &[u8], destination: &Path) -> Result<(), String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("Не удалось открыть ZIP: {e}"))?;
    fs::create_dir_all(destination).map_err(|e| format!("Не удалось создать {}: {e}", destination.display()))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("Ошибка записи ZIP #{i}: {e}"))?;
        let name = entry.enclosed_name().map(PathBuf::from)
            .ok_or_else(|| format!("Недопустимый путь в ZIP: {}", entry.name()))?;
        // Do not extract links or other special files.
        if entry.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            return Err(format!("Символическая ссылка в ZIP запрещена: {}", name.display()));
        }
        let out = destination.join(&name);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| format!("Не удалось создать {}: {e}", out.display()))?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Не удалось создать {}: {e}", parent.display()))?;
        }
        let mut file = fs::File::create(&out).map_err(|e| format!("Не удалось создать {}: {e}", out.display()))?;
        std::io::copy(&mut entry, &mut file).map_err(|e| format!("Не удалось распаковать {}: {e}", out.display()))?;
    }
    flatten_payload(destination)
}

fn flatten_payload(root: &Path) -> Result<(), String> {
    let entries = fs::read_dir(root).map_err(|e| format!("Не удалось прочитать {}: {e}", root.display()))?
        .collect::<Result<Vec<_>, _>>().map_err(|e| format!("Не удалось прочитать {}: {e}", root.display()))?;
    if entries.len() == 1 && entries[0].path().is_dir() {
        let nested = entries[0].path();
        for entry in fs::read_dir(&nested).map_err(|e| format!("Не удалось прочитать {}: {e}", nested.display()))? {
            let entry = entry.map_err(|e| format!("Не удалось прочитать {}: {e}", nested.display()))?;
            let target = root.join(entry.file_name());
            fs::rename(entry.path(), &target).map_err(|e| format!("Не удалось переместить в {}: {e}", target.display()))?;
        }
        fs::remove_dir(&nested).map_err(|e| format!("Не удалось удалить {}: {e}", nested.display()))?;
    }
    Ok(())
}

// Remove Windows read-only attributes only from a disposable tree, never the live core.
pub fn remove_tree(path: &Path) -> Result<(), String> {
    if !path.exists() { return Ok(()); }
    fn clear(path: &Path) -> Result<(), String> {
        let meta = fs::symlink_metadata(path).map_err(|e| format!("Не удалось прочитать {}: {e}", path.display()))?;
        if meta.is_dir() && !meta.file_type().is_symlink() {
            for item in fs::read_dir(path).map_err(|e| format!("Не удалось прочитать {}: {e}", path.display()))? {
                clear(&item.map_err(|e| format!("Ошибка чтения {}: {e}", path.display()))?.path())?;
            }
        }
        #[cfg(windows)]
        if meta.permissions().readonly() {
            let mut permissions = meta.permissions();
            permissions.set_readonly(false);
            fs::set_permissions(path, permissions).map_err(|e| format!("Не удалось снять readonly с {}: {e}", path.display()))?;
        }
        Ok(())
    }
    clear(path)?;
    fs::remove_dir_all(path).map_err(|e| format!("Не удалось удалить {}: {e}", path.display()))
}

/// Preserve user lists anywhere under lists/ and merge the complete utils tree.
pub fn preserve_user_data(old: &Path, staged: &Path) -> Result<(), String> {
    fn copy_tree(src: &Path, dst: &Path, user_only: bool) -> Result<(), String> {
        if !src.exists() { return Ok(()); }
        let meta = fs::symlink_metadata(src).map_err(|e| format!("Не удалось прочитать {}: {e}", src.display()))?;
        if meta.file_type().is_symlink() { return Err(format!("Ссылка в пользовательских данных запрещена: {}", src.display())); }
        if meta.is_dir() {
            for entry in fs::read_dir(src).map_err(|e| format!("Не удалось прочитать {}: {e}", src.display()))? {
                let entry = entry.map_err(|e| format!("Ошибка чтения {}: {e}", src.display()))?;
                copy_tree(&entry.path(), &dst.join(entry.file_name()), user_only)?;
            }
        } else if meta.is_file() && (!user_only || src.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase().ends_with("-user.txt")) {
            let parent = dst.parent().ok_or_else(|| format!("Нет родительской папки: {}", dst.display()))?;
            fs::create_dir_all(parent).map_err(|e| format!("Не удалось создать {}: {e}", parent.display()))?;
            if dst.exists() {
                let mut perms = fs::metadata(dst).map_err(|e| format!("Не удалось прочитать {}: {e}", dst.display()))?.permissions();
                #[cfg(windows)]
                if perms.readonly() { perms.set_readonly(false); fs::set_permissions(dst, perms).map_err(|e| format!("Не удалось снять readonly с {}: {e}", dst.display()))?; }
                #[cfg(not(windows))]
                let _ = &mut perms;
            }
            fs::copy(src, dst).map_err(|e| format!("Не удалось скопировать {} в {}: {e}", src.display(), dst.display()))?;
        }
        Ok(())
    }
    copy_tree(&old.join("lists"), &staged.join("lists"), true)?;
    copy_tree(&old.join("utils"), &staged.join("utils"), false)
}

pub fn list_bat_files(root: &Path) -> Result<Vec<String>, String> {
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut result = Vec::new();
    fn visit(dir: &Path, root: &Path, out: &mut Vec<String>) -> Result<(), String> {
        for item in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let item = item.map_err(|e| e.to_string())?;
            let path = item.path();
            if path.is_dir() {
                visit(&path, root, out)?;
            } else if path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("bat"))
                && !path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .starts_with("service")
            {
                out.push(
                    path.strip_prefix(root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
        Ok(())
    }
    visit(root, root, &mut result)?;
    result.sort();
    Ok(result)
}

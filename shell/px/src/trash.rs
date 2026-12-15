// Положить в корзину по спецификации freedesktop: ~/.local/share/Trash для домашнего диска,
// <точка монтирования>/.Trash-<uid> для остальных (общая с Dolphin, Nautilus, gio trash). Одно на всех:
// yami-files (там же список, возврат, очистка) и yami-view. Диск приносят со стороны, поэтому корзина на
// нём — только своя настоящая папка: не ссылка, наша, 0700; запись о файле создаётся первой и атомарно.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub fn uid() -> u32 {
    // SAFETY: getuid не ошибается и ничего не трогает
    unsafe { libc::getuid() }
}

pub fn home_trash() -> PathBuf {
    crate::paths::data_dir().join("Trash")
}

/// точка монтирования, на которой лежит p (родитель канонизируется, чтобы симлинки в пути не сбивали dev)
pub fn topdir(p: &Path) -> Option<PathBuf> {
    let abs = abs_path(p)?;
    let dev = std::fs::symlink_metadata(&abs).ok()?.dev();
    let parent_real = abs.parent().and_then(|d| std::fs::canonicalize(d).ok())?;
    let mut cur = match abs.file_name() {
        Some(n) => parent_real.join(n),
        None => parent_real,
    };
    loop {
        let parent = cur.parent()?.to_path_buf();
        if std::fs::metadata(&parent).ok()?.dev() != dev {
            return Some(cur);
        }
        if parent == Path::new("/") {
            return Some(parent);
        }
        cur = parent;
    }
}

/// абсолютный путь без раскрытия самой конечной ссылки (если p — симлинк, кладём в корзину именно его)
fn abs_path(p: &Path) -> Option<PathBuf> {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(p)
    };
    let parent = abs.parent().and_then(|d| std::fs::canonicalize(d).ok());
    match (parent, abs.file_name()) {
        (Some(d), Some(n)) => Some(d.join(n)),
        _ => Some(abs),
    }
}

/// настоящая папка (не ссылка) и наша
pub fn own_dir(d: &Path) -> bool {
    std::fs::symlink_metadata(d).is_ok_and(|m| m.is_dir() && m.uid() == uid())
}

/// настоящая папка, наша и без прав для группы/остальных (0700)
fn private_own_dir(d: &Path) -> bool {
    std::fs::symlink_metadata(d).is_ok_and(|m| m.is_dir() && m.uid() == uid() && (m.mode() & 0o077 == 0))
}

/// корзина на чужом диске — настоящая: сама .Trash-<uid> и её files — наши папки, не ссылки; info —
/// тоже, если есть. Диск приносят со стороны: files, сделанная ссылкой на /home, показала бы домашние
/// папки «файлами в корзине», и «очистить корзину» удалила бы их на самом деле. Та же проверка у glib
pub fn real_trash(t: &Path) -> bool {
    let info = t.join("info");
    own_dir(t) && own_dir(&t.join("files")) && (std::fs::symlink_metadata(&info).is_err() || own_dir(&info))
}

/// создать подпапку корзины, не проходя по существующим ссылкам
fn ensure_sub(d: &Path) -> bool {
    use std::os::unix::fs::DirBuilderExt;
    match std::fs::symlink_metadata(d) {
        Ok(_) => own_dir(d),
        Err(_) => std::fs::DirBuilder::new().mode(0o700).create(d).is_ok() && own_dir(d),
    }
}

/// корзина для p и корень его диска (None — домашняя); ht — домашняя корзина в папке данных data
fn trash_for(p: &Path, ht: &Path, data: &Path) -> Option<(PathBuf, Option<PathBuf>)> {
    use std::os::unix::fs::DirBuilderExt;
    let ht = ht.to_path_buf();
    let _ = std::fs::create_dir_all(data);
    if std::fs::symlink_metadata(&ht).is_err() {
        let _ = std::fs::DirBuilder::new().mode(0o700).create(&ht);
    }
    let hdev = std::fs::metadata(&ht).or_else(|_| std::fs::metadata(data)).ok()?.dev();
    let pdev = std::fs::symlink_metadata(p).ok()?.dev();
    if hdev == pdev {
        // у новой учётной записи корзины ещё нет: files и info делаются здесь с 0700, не проходя по ссылкам
        if ensure_sub(&ht) && ensure_sub(&ht.join("files")) && ensure_sub(&ht.join("info")) && real_trash(&ht) {
            return Some((ht, None));
        }
        return None;
    }
    let top = topdir(p)?;
    let t = top.join(format!(".Trash-{}", uid()));
    // под этим именем уже что-то не наше или открытое всем (ссылка, чужая папка, 0777): туда не кладём
    match std::fs::symlink_metadata(&t) {
        Ok(_) => {
            if !private_own_dir(&t) {
                return None;
            }
        }
        Err(_) => {
            use std::os::unix::fs::DirBuilderExt;
            if std::fs::DirBuilder::new().mode(0o700).create(&t).is_err() || !private_own_dir(&t) {
                return None;
            }
        }
    }
    if ensure_sub(&t.join("files")) && ensure_sub(&t.join("info")) && real_trash(&t) {
        return Some((t, Some(top)));
    }
    None
}

/// байты пути для строки Path= в .trashinfo: не-UTF-8 имена не портятся
pub fn enc_bytes(bytes: &[u8]) -> String {
    let mut o = String::new();
    for &b in bytes {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// путь для строки Path= в .trashinfo: байты как есть, кроме безопасных — %XX
pub fn enc(s: &str) -> String {
    enc_bytes(s.as_bytes())
}

fn stamp() -> String {
    let t = crate::time::local_now();
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.year, t.mon, t.day, t.hour, t.min, t.sec)
}

pub enum PutErr {
    /// корзины для этого диска нет и не будет (под её именем чужое, диск только для чтения)
    NoTrash,
    Io(std::io::Error),
}

/// в корзину; Ok — путь в корзине. Занятое имя — «имя (2)»
pub fn put(p: &Path) -> Result<PathBuf, PutErr> {
    put_in(p, &home_trash(), &crate::paths::data_dir())
}

fn put_in(p: &Path, ht: &Path, data: &Path) -> Result<PathBuf, PutErr> {
    use std::ffi::OsString;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let abs = abs_path(p).ok_or(PutErr::NoTrash)?;
    let (t, top) = trash_for(&abs, ht, data).ok_or(PutErr::NoTrash)?;
    let files = t.join("files");
    let info = t.join("info");
    let name_os = abs.file_name().filter(|n| !n.is_empty()).ok_or(PutErr::NoTrash)?.to_os_string();
    let name_bytes = name_os.as_bytes();
    // .trashinfo создаётся первым и атомарно (O_EXCL): ссылку на его месте он не пройдёт, второй процесс
    // с тем же именем возьмёт следующее
    let mut target = files.join(&name_os);
    let mut n = 1;
    let infofile = loop {
        let mut tn = target.file_name().unwrap_or_default().to_os_string();
        tn.push(".trashinfo");
        let ip = info.join(&tn);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&ip) {
            // в files под этим именем уже лежит что-то без записи: не затирать, следующее имя
            Ok(_) if std::fs::symlink_metadata(&target).is_ok() => {
                let _ = std::fs::remove_file(&ip);
            }
            Ok(mut f) => {
                use std::io::Write;
                let shown = match &top {
                    Some(top) => abs.strip_prefix(top).unwrap_or(&abs).as_os_str().as_bytes(),
                    None => abs.as_os_str().as_bytes(),
                };
                if let Err(e) = write!(f, "[Trash Info]\nPath={}\nDeletionDate={}\n", enc_bytes(shown), stamp()) {
                    drop(f);
                    let _ = std::fs::remove_file(&ip);
                    return Err(PutErr::Io(e));
                }
                break ip;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(PutErr::Io(e)),
        }
        n += 1;
        if n > 10_000 {
            return Err(PutErr::Io(std::io::Error::from(std::io::ErrorKind::AlreadyExists)));
        }
        let dot = name_bytes.iter().rposition(|&b| b == b'.').filter(|&i| i > 0);
        let mut next = Vec::with_capacity(name_bytes.len() + 16);
        match dot {
            Some(i) => {
                next.extend_from_slice(&name_bytes[..i]);
                next.extend_from_slice(format!(" ({n})").as_bytes());
                next.extend_from_slice(&name_bytes[i..]);
            }
            None => {
                next.extend_from_slice(name_bytes);
                next.extend_from_slice(format!(" ({n})").as_bytes());
            }
        }
        target = files.join(OsString::from_vec(next));
    };
    if let Err(e) = std::fs::rename(&abs, &target) {
        let _ = std::fs::remove_file(&infofile);
        return Err(PutErr::Io(e));
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::{put_in, real_trash};

    /// у новой учётной записи корзины нет совсем: первое удаление делает её само; одинаковые имена
    /// не затирают друг друга, запись о файле лежит рядом
    #[test]
    fn the_first_file_makes_the_home_trash() {
        let d = crate::paths::private_tmp("trash-home").unwrap();
        let data = d.join("share");
        std::fs::create_dir_all(&data).unwrap();
        let ht = data.join("Trash");
        let a = d.join("note.txt");
        std::fs::write(&a, b"one").unwrap();
        let got = put_in(&a, &ht, &data).ok().expect("into a trash that did not exist");
        assert_eq!(got, ht.join("files/note.txt"));
        assert!(!a.exists() && std::fs::read(&got).unwrap() == b"one");
        let info = std::fs::read_to_string(ht.join("info/note.txt.trashinfo")).unwrap();
        assert!(info.starts_with("[Trash Info]\nPath=") && info.contains("DeletionDate="), "{info}");
        std::fs::write(&a, b"two").unwrap();
        assert_eq!(put_in(&a, &ht, &data).ok(), Some(ht.join("files/note (2).txt")));
        assert!(ht.join("info/note (2).txt.trashinfo").is_file() && std::fs::read(&got).unwrap() == b"one");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// корзина на принесённом диске, собранная из ссылок, — не корзина: то, на что она указывает, не
    /// показывается «файлами в корзине» и не удаляется её очисткой
    #[test]
    fn a_trash_made_of_links_is_not_a_trash() {
        let d = crate::paths::private_tmp("trash-test").unwrap();
        let home = d.join("home");
        std::fs::create_dir_all(home.join("alice/Documents")).unwrap();
        let mk = |disk: &str| {
            let t = d.join(disk).join(".Trash-1000");
            std::fs::create_dir_all(&t).unwrap();
            t
        };
        // как её делает любой файловый менеджер
        let good = mk("good");
        std::fs::create_dir_all(good.join("files")).unwrap();
        std::fs::create_dir_all(good.join("info")).unwrap();
        assert!(real_trash(&good));
        // без info (ещё ничего не удаляли) — тоже корзина
        let fresh = mk("fresh");
        std::fs::create_dir_all(fresh.join("files")).unwrap();
        assert!(real_trash(&fresh));
        // files — ссылка на /home: «в корзине» оказались бы домашние папки
        let bait = mk("bait");
        std::fs::create_dir_all(bait.join("info")).unwrap();
        std::os::unix::fs::symlink(&home, bait.join("files")).unwrap();
        assert!(bait.join("files/alice").is_dir(), "the link does lead to the home folders");
        assert!(!real_trash(&bait));
        // сама .Trash-<uid> — ссылка
        std::fs::create_dir_all(d.join("linked")).unwrap();
        std::os::unix::fs::symlink(&good, d.join("linked/.Trash-1000")).unwrap();
        assert!(!real_trash(&d.join("linked/.Trash-1000")));
        // info — ссылка
        let info = mk("info");
        std::fs::create_dir_all(info.join("files")).unwrap();
        std::os::unix::fs::symlink(&home, info.join("info")).unwrap();
        assert!(!real_trash(&info));
        // файл вместо папки, и вовсе ничего
        let file = mk("file");
        std::fs::write(file.join("files"), b"").unwrap();
        assert!(!real_trash(&file) && !real_trash(&d.join("nothing/.Trash-1000")));
        assert!(home.join("alice/Documents").is_dir());
        let _ = std::fs::remove_dir_all(&d);
    }
}

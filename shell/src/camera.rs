// Кто держит камеру, для индикатора приватности (privacy.rs): inotify на /dev/video* будит нить при
// каждом открытии и закрытии (опроса нет), тогда она смотрит, чьи процессы держат эти файлы. Камеру,
// подключённую позже, нить замечает, пересматривая /dev раз в 30 с. Нить живёт, только пока индикатор
// камеры в баре: убрали — она выходит при следующем пробуждении. Идея из форка yami-lite.

use crate::app::Msg;
use calloop::channel::Sender;
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

static WANT: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);
static WAKE_FD: AtomicI32 = AtomicI32::new(-1);

fn wake_watch() {
    let fd = WAKE_FD.load(Ordering::Acquire);
    if fd >= 0 {
        let one: u64 = 1;
        // SAFETY: eventfd живёт до конца процесса
        unsafe { libc::write(fd, &one as *const u64 as *const libc::c_void, 8) };
    }
}

fn ensure_wake() -> i32 {
    let fd = WAKE_FD.load(Ordering::Acquire);
    if fd >= 0 {
        return fd;
    }
    // SAFETY: eventfd для немедленного пробуждения poll при переключении WANT
    let n = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
    if n >= 0 && WAKE_FD.compare_exchange(-1, n, Ordering::AcqRel, Ordering::Acquire).is_err() {
        unsafe { libc::close(n) };
    }
    WAKE_FD.load(Ordering::Acquire)
}

fn devices() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir("/dev").into_iter().flatten().flatten().map(|e| e.path().to_string_lossy().into_owned()).filter(|p| p.starts_with("/dev/video")).collect();
    v.sort();
    v
}

/// имена процессов, у которых открыта камера (чужие /proc не покажет — видны только свои программы).
/// Камера через PipeWire (портал Camera) открыта самим pipewire: тогда имя — «pipewire»
fn users() -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else { continue };
        if fds.flatten().any(|f| std::fs::read_link(f.path()).is_ok_and(|t| t.as_os_str().as_encoded_bytes().starts_with(b"/dev/video"))) {
            let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default().trim().to_string();
            if !comm.is_empty() && !out.contains(&comm) {
                out.push(comm);
            }
        }
    }
    out
}

/// индикатор камеры в баре (или нет); нить запускается по первому требованию
pub fn want(on: bool, tx: &Sender<Msg>) {
    WANT.store(on, Ordering::SeqCst);
    wake_watch();
    if !on || RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let tx = tx.clone();
    let ok = std::thread::Builder::new().name("camera".into()).spawn(move || {
        // want(true) между выходом из watch и снятием RUNNING вернулся бы ни с чем: нить забирает его сама.
        // Огонёк гаснет, пока RUNNING ещё у этой нити: новая не успеет прислать своё раньше этого
        while watch(&tx) {
            let _ = tx.send(Msg::Camera(vec![]));
            RUNNING.store(false, Ordering::SeqCst);
            if !WANT.load(Ordering::SeqCst) || RUNNING.swap(true, Ordering::SeqCst) {
                return;
            }
        }
        RUNNING.store(false, Ordering::SeqCst);
    });
    if ok.is_err() {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

/// true — вышла, потому что больше не нужна; false — inotify нет или шелл уходит
fn watch(tx: &Sender<Msg>) -> bool {
    // SAFETY: IN_NONBLOCK защищает слив очереди от вечного чтения; fd закрывается здесь же
    let mut fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    if fd < 0 {
        return false;
    }
    let wfd = ensure_wake();
    let mut watched: Vec<String> = vec![];
    let mut last: Option<Vec<String>> = None;
    let mut buf = [0u8; 4096];
    while WANT.load(Ordering::Relaxed) {
        let now = devices();
        if now != watched {
            for d in &now {
                if let Ok(c) = CString::new(d.as_str()) {
                    unsafe { libc::inotify_add_watch(fd, c.as_ptr(), libc::IN_OPEN | libc::IN_CLOSE_WRITE | libc::IN_CLOSE_NOWRITE) };
                }
            }
            watched = now;
        }
        let u = if watched.is_empty() { vec![] } else { users() };
        if last.as_ref() != Some(&u) {
            if tx.send(Msg::Camera(u.clone())).is_err() {
                unsafe { libc::close(fd) };
                return false;
            }
            last = Some(u);
        }
        // ждать события камеры не дольше 30 с (или мгновенно проснуться по eventfd при смене WANT)
        let mut pfds = [
            libc::pollfd { fd, events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: wfd, events: libc::POLLIN, revents: 0 },
        ];
        let nfds = if wfd >= 0 { 2 } else { 1 };
        let r = unsafe { libc::poll(pfds.as_mut_ptr(), nfds, 30_000) };
        if r > 0 {
            if nfds == 2 && (pfds[1].revents & libc::POLLIN) != 0 {
                let mut v = 0u64;
                unsafe { libc::read(wfd, &mut v as *mut u64 as *mut libc::c_void, 8) };
            }
            if (pfds[0].revents & (libc::POLLERR | libc::POLLNVAL | libc::POLLHUP)) != 0 {
                // сломанный дескриптор: пересоздать inotify вместо 100% CPU цикла
                unsafe { libc::close(fd) };
                fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
                if fd < 0 {
                    return false;
                }
                watched.clear();
                std::thread::sleep(std::time::Duration::from_millis(250));
                continue;
            }
            if (pfds[0].revents & libc::POLLIN) != 0 {
                while unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) } > 0 {}
                // открытие и закрытие идут пачкой: дать программе договорить
                std::thread::sleep(std::time::Duration::from_millis(150));
                while unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) } > 0 {}
            }
        }
    }
    unsafe { libc::close(fd) };
    true
}

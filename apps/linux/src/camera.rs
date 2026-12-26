//! The QR code of an invitation, read with a camera of the computer through Video4Linux.
//! A picture stays in this process: it is shown, searched for a code and dropped.
use super::*;
use std::fs::{File, OpenOptions};
use std::mem::size_of;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

// The structures of linux/videodev2.h, as a 64-bit kernel lays them out.
#[repr(C)]
struct Capability {
    driver: [u8; 16],
    card: [u8; 32],
    bus_info: [u8; 32],
    version: u32,
    capabilities: u32,
    device_caps: u32,
    reserved: [u32; 3],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct PixFormat {
    width: u32,
    height: u32,
    pixelformat: u32,
    field: u32,
    bytesperline: u32,
    sizeimage: u32,
    colorspace: u32,
    private: u32,
    flags: u32,
    encoding: u32,
    quantization: u32,
    transfer: u32,
}
// The kernel's union also holds structures with pointers, so it is aligned like one.
#[repr(C)]
union FormatBody {
    pix: PixFormat,
    raw: [u64; 25],
}
#[repr(C)]
struct Format {
    kind: u32,
    body: FormatBody,
}
#[repr(C)]
struct RequestBuffers {
    count: u32,
    kind: u32,
    memory: u32,
    capabilities: u32,
    flags: u8,
    reserved: [u8; 3],
}
#[repr(C)]
struct Buffer {
    index: u32,
    kind: u32,
    bytesused: u32,
    flags: u32,
    field: u32,
    timestamp: [i64; 2],
    timecode: [u32; 4],
    sequence: u32,
    memory: u32,
    offset: u64,
    length: u32,
    reserved: u32,
    request: i32,
}
const _: () = assert!(size_of::<Capability>() == 104);
const _: () = assert!(size_of::<Format>() == 208);
const _: () = assert!(size_of::<RequestBuffers>() == 20);
const _: () = assert!(size_of::<Buffer>() == 88);

const fn request(direction: u64, number: u64, size: usize) -> u64 {
    direction << 30 | (size as u64) << 16 | (b'V' as u64) << 8 | number
}
const QUERYCAP: u64 = request(2, 0, size_of::<Capability>());
const G_FMT: u64 = request(3, 4, size_of::<Format>());
const S_FMT: u64 = request(3, 5, size_of::<Format>());
const REQBUFS: u64 = request(3, 8, size_of::<RequestBuffers>());
const QUERYBUF: u64 = request(3, 9, size_of::<Buffer>());
const QBUF: u64 = request(3, 15, size_of::<Buffer>());
const DQBUF: u64 = request(3, 17, size_of::<Buffer>());
const STREAMON: u64 = request(1, 18, size_of::<i32>());
const STREAMOFF: u64 = request(1, 19, size_of::<i32>());
const CAPTURE: u32 = 1;
const MMAP: u32 = 1;
const CAP_VIDEO_CAPTURE: u32 = 0x0000_0001;
const CAP_STREAMING: u32 = 0x0400_0000;
const CAP_DEVICE_CAPS: u32 = 0x8000_0000;

const fn fourcc(name: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*name)
}
/// The layouts of a picture whose brightness can be read without a decoder, each with the
/// distance between two samples of brightness and the place of the first one.
const LAYOUTS: [(u32, usize, usize); 5] = [
    (fourcc(b"YUYV"), 2, 0),
    (fourcc(b"UYVY"), 2, 1),
    (fourcc(b"NV12"), 1, 0),
    (fourcc(b"YU12"), 1, 0),
    (fourcc(b"GREY"), 1, 0),
];

fn control<T>(file: &File, request: u64, argument: &mut T) -> std::io::Result<()> {
    loop {
        // SAFETY: the request names the structure that `argument` points to.
        if unsafe { libc::ioctl(file.as_raw_fd(), request as _, argument as *mut T) } == 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}
fn open(path: &Path) -> std::io::Result<(File, String)> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    // SAFETY: the structure is plain numbers and bytes, for which zero is a value.
    let mut capability: Capability = unsafe { std::mem::zeroed() };
    control(&file, QUERYCAP, &mut capability)?;
    let caps = if capability.capabilities & CAP_DEVICE_CAPS != 0 {
        capability.device_caps
    } else {
        capability.capabilities
    };
    if caps & CAP_VIDEO_CAPTURE == 0 || caps & CAP_STREAMING == 0 {
        return Err(std::io::ErrorKind::Unsupported.into());
    }
    let end = capability.card.iter().position(|&b| b == 0).unwrap_or(32);
    Ok((
        file,
        String::from_utf8_lossy(&capability.card[..end]).into_owned(),
    ))
}

/// The cameras that this user may open, in the order of their numbers, each with its name.
pub fn devices() -> Vec<(PathBuf, String)> {
    let mut found: Vec<(u32, PathBuf, String)> = std::fs::read_dir("/dev")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let number = entry
                .file_name()
                .to_str()?
                .strip_prefix("video")?
                .parse()
                .ok()?;
            let path = entry.path();
            let (_, name) = open(&path).ok()?;
            Some((number, path, name))
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .map(|(_, path, name)| (path, name))
        .collect()
}

struct Mapping {
    start: *mut libc::c_void,
    length: usize,
}
struct Camera {
    file: File,
    maps: Vec<Mapping>,
    width: usize,
    height: usize,
    stride: usize,
    step: usize,
    first: usize,
}
impl Camera {
    fn start(path: &Path) -> Result<Self> {
        let (file, _) = open(path).context(t("Could not open the camera."))?;
        // The layout that the camera has now is asked for first, and then the others in turn.
        // SAFETY: as above.
        let mut current: Format = unsafe { std::mem::zeroed() };
        current.kind = CAPTURE;
        let now = match control(&file, G_FMT, &mut current) {
            // SAFETY: a capture of video fills the member for pictures.
            Ok(()) => unsafe { current.body.pix.pixelformat },
            Err(_) => 0,
        };
        let mut layouts = LAYOUTS;
        layouts.sort_by_key(|&(code, ..)| code != now);
        let mut chosen = None;
        for (code, step, first) in layouts {
            // SAFETY: as above.
            let mut format: Format = unsafe { std::mem::zeroed() };
            format.kind = CAPTURE;
            format.body.pix = PixFormat {
                width: 1280,
                height: 720,
                pixelformat: code,
                ..unsafe { std::mem::zeroed() }
            };
            // A driver answers with the nearest picture that it has, also in another layout.
            if control(&file, S_FMT, &mut format).is_ok() {
                // SAFETY: as above.
                let pix = unsafe { format.body.pix };
                if pix.pixelformat == code {
                    chosen = Some((pix, step, first));
                    break;
                }
            }
        }
        let (pix, step, first) = chosen.context(t("Unsupported camera format."))?;
        let (width, height) = (pix.width as usize, pix.height as usize);
        let stride = (pix.bytesperline as usize).max(width * step);
        ensure!(width >= 160 && height >= 120, t("Image too small."));
        let mut wanted = RequestBuffers {
            count: 4,
            kind: CAPTURE,
            memory: MMAP,
            capabilities: 0,
            flags: 0,
            reserved: [0; 3],
        };
        control(&file, REQBUFS, &mut wanted).context(t("Could not read the camera image."))?;
        ensure!(wanted.count > 0, t("Could not read the camera image."));
        let mut camera = Self {
            file,
            maps: Vec::new(),
            width,
            height,
            stride,
            step,
            first,
        };
        for index in 0..wanted.count {
            // SAFETY: as above.
            let mut buffer: Buffer = unsafe { std::mem::zeroed() };
            (buffer.index, buffer.kind, buffer.memory) = (index, CAPTURE, MMAP);
            control(&camera.file, QUERYBUF, &mut buffer)?;
            // SAFETY: the kernel named this length and offset for a mapping of the device.
            let start = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    buffer.length as usize,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_SHARED,
                    camera.file.as_raw_fd(),
                    buffer.offset as libc::off_t,
                )
            };
            ensure!(
                start != libc::MAP_FAILED,
                t("Could not read the camera image.")
            );
            camera.maps.push(Mapping {
                start,
                length: buffer.length as usize,
            });
            control(&camera.file, QBUF, &mut buffer)?;
        }
        let mut kind = CAPTURE as i32;
        control(&camera.file, STREAMON, &mut kind).context(t("Could not start the camera."))?;
        Ok(camera)
    }
    /// The brightness of the next picture, row after row, or nothing when none came in time.
    fn picture(&mut self) -> Result<Option<Vec<u8>>> {
        let mut wait = libc::pollfd {
            fd: self.file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one descriptor is passed, and it lives as long as the file.
        if unsafe { libc::poll(&mut wait, 1, 100) } <= 0 {
            return Ok(None);
        }
        ensure!(wait.revents & libc::POLLIN != 0, t("Camera stopped."));
        // SAFETY: as above.
        let mut buffer: Buffer = unsafe { std::mem::zeroed() };
        (buffer.kind, buffer.memory) = (CAPTURE, MMAP);
        match control(&self.file, DQBUF, &mut buffer) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(None),
            Err(e) => return Err(e).context(t("Camera stopped.")),
        }
        let map = self
            .maps
            .get(buffer.index as usize)
            .context(t("Camera stopped."))?;
        let used = (buffer.bytesused as usize).min(map.length);
        // SAFETY: the mapping holds `length` bytes until this camera is dropped, and the
        // driver does not write to a buffer that it has handed over.
        let data = unsafe { std::slice::from_raw_parts(map.start as *const u8, used) };
        let last = self.stride * (self.height - 1) + self.step * (self.width - 1) + self.first;
        let luma = (last < used).then(|| {
            let mut luma = Vec::with_capacity(self.width * self.height);
            for row in data.chunks(self.stride).take(self.height) {
                luma.extend(row[self.first..].iter().step_by(self.step).take(self.width));
            }
            luma
        });
        control(&self.file, QBUF, &mut buffer).context(t("Camera stopped."))?;
        Ok(luma)
    }
}
impl Drop for Camera {
    fn drop(&mut self) {
        let mut kind = CAPTURE as i32;
        let _ = control(&self.file, STREAMOFF, &mut kind);
        for map in &self.maps {
            // SAFETY: each mapping was made by `start` and is used by nothing else.
            unsafe { libc::munmap(map.start, map.length) };
        }
    }
}

/// The text of the first QR code in a picture of `width` by `height` samples of brightness.
fn read(luma: &[u8], width: usize, height: usize) -> Option<String> {
    let mut image =
        rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| luma[y * width + x]);
    image
        .detect_grids()
        .into_iter()
        .find_map(|grid| grid.decode().ok())
        .map(|(_, text)| text)
}

enum Seen {
    Text(String),
    Stopped(String),
}
/// A smaller picture as a mirror shows it: its width, its height and three bytes a point.
type Shown = (i32, i32, Vec<u8>);
/// One camera at work on a thread of its own, until it is dropped.
struct Watch {
    stop: Arc<AtomicBool>,
    /// The newest picture that the window has not taken yet. An older one is dropped.
    shown: Arc<Mutex<Option<Shown>>>,
    seen: mpsc::Receiver<Seen>,
    thread: Option<JoinHandle<()>>,
}
impl Watch {
    fn new(path: PathBuf) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let shown = Arc::new(Mutex::new(None));
        let (send, seen) = mpsc::channel();
        let (stopped, newest) = (stop.clone(), shown.clone());
        let thread = std::thread::spawn(move || {
            let outcome = (|| -> Result<()> {
                let mut camera = Camera::start(&path)?;
                let (width, height) = (camera.width, camera.height);
                let scale = width.div_ceil(640);
                let mut searched = Instant::now() - Duration::from_secs(1);
                while !stopped.load(Ordering::Relaxed) {
                    let Some(luma) = camera.picture()? else {
                        continue;
                    };
                    let (w, h) = (width / scale, height / scale);
                    let mut small = Vec::with_capacity(w * h * 3);
                    for y in 0..h {
                        for x in (0..w).rev() {
                            small.extend([luma[y * scale * width + x * scale]; 3]);
                        }
                    }
                    *newest.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some((w as i32, h as i32, small));
                    // A search takes longer than the camera needs for its next picture.
                    if searched.elapsed() >= Duration::from_millis(150) {
                        if let Some(text) = read(&luma, width, height) {
                            if send.send(Seen::Text(text)).is_err() {
                                break;
                            }
                        }
                        searched = Instant::now();
                    }
                }
                Ok(())
            })();
            if let Err(e) = outcome {
                let _ = send.send(Seen::Stopped(e.to_string()));
            }
        });
        Self {
            stop,
            shown,
            seen,
            thread: Some(thread),
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        // The camera is closed before the window that showed it is gone.
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Ui {
    /// Shows what a camera sees until it reads an invitation, and gives the text of that.
    pub(crate) async fn scan_invite(
        &self,
        parent: &impl IsA<gtk::Window>,
        cameras: Vec<(PathBuf, String)>,
    ) -> Option<String> {
        let first = cameras.first()?.0.clone();
        let view = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Contain)
            .width_request(480)
            .height_request(270)
            .build();
        speak_as(&view, t("Camera preview"));
        let status = crate::commands::message(t("Scan the invitation QR code"));
        let body = gtk::Box::new(Vertical, 8);
        // Two cameras of one name are told apart by their devices.
        let names: Vec<String> = cameras
            .iter()
            .map(|(path, name)| {
                let device = path.file_name().unwrap_or_default().to_string_lossy();
                match cameras.iter().filter(|(_, other)| other == name).count() {
                    1 => name.clone(),
                    _ => format!("{name}（{device}）"),
                }
            })
            .collect();
        let name = gtk::Label::builder()
            .label(&names[0])
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let other = gtk::Button::with_label(t("Switch camera"));
        if cameras.len() > 1 {
            let row = gtk::Box::new(Horizontal, 8);
            row.append(&name);
            row.append(&other);
            body.append(&row);
        }
        body.append(&view);
        body.append(&status);
        let dialog = self.dialog_in(parent, t("Scan invitation QR code"), &body);
        dialog.add_button(t("Cancel"), gtk::ResponseType::Cancel);
        if cameras.len() > 1 {
            gtk::prelude::GtkWindowExt::set_focus(&dialog, Some(&other));
        }
        let watch = Rc::new(RefCell::new(Some(Watch::new(first))));
        let found = Rc::new(RefCell::new(None));
        let chosen = Cell::new(0);
        other.connect_clicked({
            let (watch, status, view) = (watch.clone(), status.clone(), view.clone());
            move |_| {
                chosen.set((chosen.get() + 1) % cameras.len());
                name.set_text(&names[chosen.get()]);
                // The camera in use is closed first, and then the next one is opened.
                watch.borrow_mut().take();
                view.set_paintable(gtk::gdk::Paintable::NONE);
                status.set_text(t("Scan the invitation QR code"));
                *watch.borrow_mut() = Some(Watch::new(cameras[chosen.get()].0.clone()));
            }
        });
        let tick = glib::timeout_add_local(Duration::from_millis(40), {
            let (watch, found, dialog) = (watch.clone(), found.clone(), dialog.clone());
            move || {
                let mut latest: Option<Shown> = None;
                let mut stopped = false;
                if let Some(watch) = watch.borrow().as_ref() {
                    latest = watch.shown.lock().unwrap_or_else(|e| e.into_inner()).take();
                    for seen in watch.seen.try_iter() {
                        match seen {
                            Seen::Text(text) if text.trim().starts_with("sanukite://pair#") => {
                                *found.borrow_mut() = Some(text.trim().to_string());
                            }
                            Seen::Text(_) => {
                                status.set_text(t("Not a Sanukite Server invitation."))
                            }
                            Seen::Stopped(reason) => {
                                status.set_text(&reason);
                                stopped = true;
                            }
                        }
                    }
                }
                if let Some((w, h, data)) = latest {
                    let texture = gtk::gdk::MemoryTexture::new(
                        w,
                        h,
                        gtk::gdk::MemoryFormat::R8g8b8,
                        &glib::Bytes::from_owned(data),
                        w as usize * 3,
                    );
                    view.set_paintable(Some(&texture));
                }
                if stopped {
                    watch.borrow_mut().take();
                }
                if found.borrow().is_some() {
                    dialog.response(gtk::ResponseType::Accept);
                }
                glib::ControlFlow::Continue
            }
        });
        dialog.run_future().await;
        tick.remove();
        watch.borrow_mut().take();
        dialog.close();
        found.borrow_mut().take()
    }
}

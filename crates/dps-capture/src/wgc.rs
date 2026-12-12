//! Windows: lists the windows on screen and takes pictures of one of them
//! through Windows.Graphics.Capture. That gives the window's own picture
//! straight from the compositor, so it works for games drawn by the
//! graphics card, and for a window that something else (our own panel)
//! covers. Needs Windows 10 version 1903 or later.

use std::ffi::c_void;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dps_vision::Frame;
use windows::core::{factory, Error, IInspectable, Interface, BOOL, PWSTR};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureAccess, GraphicsCaptureAccessKind,
    GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{CloseHandle, HMODULE, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BOX, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetClientRect, GetForegroundWindow, GetWindowLongW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
};

use crate::source::{CaptureError, Grab, Place, Source, WindowInfo};

/// The least time between two pictures: a little under a thirtieth of a
/// second. A game drawing 30 or 60 times a second then gives 30 pictures a
/// second, and the reader takes every third for the operators, which it
/// wants about ten times a second.
const BETWEEN_PICTURES: Duration = Duration::from_millis(30);

/// Pictures the system keeps ready: the one being copied, the newest one
/// waiting, and room for the next to arrive.
const BUFFERS: i32 = 3;

/// Windows smaller than this inside aren't offered: tool tips, tray pop-ups.
const SMALLEST: i32 = 120;

/// The windows that could be the game's, front to back: visible, with a
/// title, not our own.
pub fn list() -> Vec<WindowInfo> {
    unsafe extern "system" fn each(hwnd: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the `Vec` below, alive for the whole of
        // `EnumWindows`, which calls this on the same thread.
        let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
        list.push(hwnd);
        BOOL(1)
    }
    see_real_pixels();
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: the callback only uses the pointer during this call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut handles as *mut Vec<HWND> as isize)) };
    handles.into_iter().filter_map(describe).collect()
}

/// Starts watching the window with this id (from [`list`]). The pictures
/// must be taken on the thread that calls this.
pub fn open(id: u64) -> Result<WindowCapture, CaptureError> {
    WindowCapture::open(window_of(id))
}

/// A window's id for the outside: the 32 bits of its handle that count.
/// Windows fills the rest with copies of the top one, which would make a
/// number too big for a web page to keep exactly.
fn id_of(hwnd: HWND) -> u64 {
    hwnd.0 as usize as u32 as u64
}

/// The window handle an id stands for.
fn window_of(id: u64) -> HWND {
    HWND(id as u32 as i32 as isize as *mut c_void)
}

/// Makes the calls on this thread answer in the screen's real pixels, not
/// in the stretched ones Windows shows to programs that don't know about
/// screen scaling. The window's picture is in real pixels.
fn see_real_pixels() {
    // SAFETY: changes only how this thread's later calls report sizes.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

fn describe(hwnd: HWND) -> Option<WindowInfo> {
    // SAFETY: plain questions about a window handle; a handle that has gone
    // stale makes them fail, which is handled.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return None;
        }
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
            return None;
        }
        // Windows of store apps that aren't really showing.
        let mut cloaked = 0u32;
        let asked = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4);
        if asked.is_ok() && cloaked != 0 {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return None;
        }
        let title = text(|buf| GetWindowTextW(hwnd, buf));
        // The desktop is a window too.
        if title.trim().is_empty() || text(|buf| GetClassNameW(hwnd, buf)) == "Progman" {
            return None;
        }
        let minimized = IsIconic(hwnd).as_bool();
        let mut inside = RECT::default();
        let (width, height) = match GetClientRect(hwnd, &mut inside) {
            Ok(()) if !minimized => (inside.right.max(0), inside.bottom.max(0)),
            _ => (0, 0),
        };
        if !minimized && (width < SMALLEST || height < SMALLEST) {
            return None;
        }
        Some(WindowInfo {
            id: id_of(hwnd),
            title,
            app: program(pid),
            width: width as u32,
            height: height as u32,
            minimized,
        })
    }
}

/// Reads a string the way the window calls hand them out.
fn text(read: impl FnOnce(&mut [u16]) -> i32) -> String {
    let mut buf = [0u16; 512];
    let len = read(&mut buf).clamp(0, buf.len() as i32) as usize;
    String::from_utf16_lossy(&buf[..len])
}

/// The name of the program with this process id, like "ffplay"; empty when
/// it can't be asked (a program run by another user).
fn program(pid: u32) -> String {
    // SAFETY: the handle is closed before returning; the buffer outlives
    // the call that fills it.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let named = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        if named.is_err() {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
        Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// The newest picture the system has sent that hasn't been copied yet.
type Waiting = Arc<Mutex<Option<Direct3D11CaptureFrame>>>;

/// One window being watched.
pub struct WindowCapture {
    hwnd: HWND,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    shared: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    /// Kept alive for as long as the session runs.
    _item: GraphicsCaptureItem,
    arrived: i64,
    waiting: Waiting,
    format: DirectXPixelFormat,
    pool_size: SizeInt32,
    /// A texture the processor can read, the size of the last picture.
    readable: Option<(ID3D11Texture2D, u32, u32)>,
    /// The last picture: the inside of the window, RGBA, rows packed.
    pixels: Vec<u8>,
    width: usize,
    height: usize,
    copied: Option<Instant>,
}

impl WindowCapture {
    fn open(hwnd: HWND) -> Result<Self, CaptureError> {
        let failed = |what: &str| {
            let what = what.to_string();
            move |e: Error| CaptureError::Failed(format!("{what}: {e}"))
        };
        see_real_pixels();
        // SAFETY: asks whether the handle is a window.
        if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            return Err(CaptureError::Closed);
        }
        // Fails harmlessly when the thread is already set up.
        // SAFETY: sets up this thread for the calls below.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
            return Err(CaptureError::Unsupported("it needs Windows 10 version 1903 or later".into()));
        }

        let (device, context) = graphics_device().map_err(failed("no graphics device"))?;
        let dxgi: IDXGIDevice = device.cast().map_err(failed("no graphics device"))?;
        // SAFETY: wraps the device made above.
        let shared: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
            .and_then(|d| d.cast())
            .map_err(failed("no graphics device"))?;

        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|e| CaptureError::Unsupported(e.to_string()))?;
        // SAFETY: `hwnd` was a window a moment ago; a stale one is refused.
        let item: GraphicsCaptureItem =
            unsafe { interop.CreateForWindow(hwnd) }.map_err(failed("this window can't be watched"))?;
        let size = item.Size().map_err(failed("this window can't be watched"))?;
        let pool_size = SizeInt32 { Width: size.Width.max(1), Height: size.Height.max(1) };

        // Red first is what the reader takes; blue first is what every
        // system offers, and is turned around while copying.
        let rgba = DirectXPixelFormat::R8G8B8A8UIntNormalized;
        let bgra = DirectXPixelFormat::B8G8R8A8UIntNormalized;
        let (pool, format) = match Direct3D11CaptureFramePool::CreateFreeThreaded(&shared, rgba, BUFFERS, pool_size) {
            Ok(pool) => (pool, rgba),
            Err(_) => {
                let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&shared, bgra, BUFFERS, pool_size)
                    .map_err(failed("this window can't be watched"))?;
                (pool, bgra)
            }
        };

        // Each picture is taken out as it arrives, so the newest is always
        // at hand: left in the pool, the newest are the ones it drops.
        let waiting: Waiting = Arc::default();
        let slot = waiting.clone();
        let arrived = pool
            .FrameArrived(&TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(move |pool, _| {
                if let Some(frame) = pool.as_ref().and_then(|pool| pool.TryGetNextFrame().ok()) {
                    if let Ok(mut slot) = slot.lock() {
                        if let Some(older) = slot.replace(frame) {
                            let _ = older.Close();
                        }
                    }
                }
                Ok(())
            }))
            .map_err(failed("this window can't be watched"))?;

        let session = pool.CreateCaptureSession(&item).map_err(failed("this window can't be watched"))?;
        // None of these exist on every system; each is a nicety. No mouse
        // pointer in the picture, no yellow border around the window, and
        // no more pictures than are read.
        let _ = session.SetIsCursorCaptureEnabled(false);
        if GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless).and_then(|asked| asked.join()).is_ok() {
            let _ = session.SetIsBorderRequired(false);
        }
        let _ = session.SetMinUpdateInterval(TimeSpan { Duration: BETWEEN_PICTURES.as_nanos() as i64 / 100 });
        session.StartCapture().map_err(failed("this window can't be watched"))?;

        Ok(Self {
            hwnd,
            device,
            context,
            shared,
            pool,
            session,
            _item: item,
            arrived,
            waiting,
            format,
            pool_size,
            readable: None,
            pixels: Vec::new(),
            width: 0,
            height: 0,
            copied: None,
        })
    }

    /// Copies the inside of the window out of `frame`. `false` when the
    /// window has no inside to show right now.
    fn copy(&mut self, frame: &Direct3D11CaptureFrame) -> Result<bool, Error> {
        let content = frame.ContentSize()?;
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        // SAFETY: the surface of a capture frame is a 2D texture.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: fills the struct.
        unsafe { texture.GetDesc(&mut desc) };

        if content.Width != self.pool_size.Width || content.Height != self.pool_size.Height {
            // The window changed size: the pictures after this one come in
            // the new size. This one still has the old size's room.
            self.pool_size = SizeInt32 { Width: content.Width.max(1), Height: content.Height.max(1) };
            self.pool.Recreate(&self.shared, self.format, BUFFERS, self.pool_size)?;
        }
        let whole = (desc.Width.min(content.Width.max(0) as u32), desc.Height.min(content.Height.max(0) as u32));
        let Some(inside) = inside_of(self.hwnd, whole) else {
            return Ok(false);
        };
        let (width, height) = (inside.right - inside.left, inside.bottom - inside.top);

        let readable = match &self.readable {
            Some((texture, w, h)) if (*w, *h) == (width, height) && same_format(texture, &desc) => texture.clone(),
            _ => {
                let wanted = D3D11_TEXTURE2D_DESC {
                    Width: width,
                    Height: height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: desc.Format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let mut made = None;
                // SAFETY: `wanted` is a full description; `made` receives
                // the texture.
                unsafe { self.device.CreateTexture2D(&wanted, None, Some(&mut made))? };
                let made = made.ok_or_else(Error::empty)?;
                self.readable = Some((made.clone(), width, height));
                made
            }
        };

        let (w, h) = (width as usize, height as usize);
        self.pixels.resize(w * h * 4, 0);
        let blue_first = desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM;
        // SAFETY: `inside` lies within the texture (see `inside_of`), and
        // `readable` is exactly its size. While mapped, the texture's
        // memory holds `height` rows, `RowPitch` bytes apart, each at least
        // `width * 4` bytes long; it's unmapped before returning.
        unsafe {
            self.context.CopySubresourceRegion(&readable, 0, 0, 0, 0, &texture, 0, Some(&inside));
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&readable, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let pitch = mapped.RowPitch as usize;
            if mapped.pData.is_null() || pitch < w * 4 {
                self.context.Unmap(&readable, 0);
                return Err(Error::empty());
            }
            let from = std::slice::from_raw_parts(mapped.pData as *const u8, pitch * (h - 1) + w * 4);
            for (row, out) in self.pixels.chunks_exact_mut(w * 4).enumerate() {
                let line = &from[row * pitch..][..w * 4];
                if blue_first {
                    for (o, &[b, g, r, a]) in out.as_chunks_mut::<4>().0.iter_mut().zip(line.as_chunks::<4>().0) {
                        *o = [r, g, b, a];
                    }
                } else {
                    out.copy_from_slice(line);
                }
            }
            self.context.Unmap(&readable, 0);
        }
        self.width = w;
        self.height = h;
        Ok(true)
    }

    fn take_waiting(&self) -> Option<Direct3D11CaptureFrame> {
        self.waiting.lock().ok().and_then(|mut slot| slot.take())
    }
}

impl Source for WindowCapture {
    fn grab(&mut self) -> Result<Grab, CaptureError> {
        // SAFETY: plain questions about the window handle.
        let (there, shown) = unsafe {
            let hwnd = self.hwnd;
            (IsWindow(Some(hwnd)).as_bool(), IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool())
        };
        if !there {
            return Err(CaptureError::Closed);
        }
        // Minimised, or hidden altogether (to the tray, by a boss key).
        if !shown {
            if let Some(frame) = self.take_waiting() {
                let _ = frame.Close();
            }
            return Ok(Grab::Hidden);
        }
        // The newest picture waits until it's time for the next one; if the
        // screen stops changing meanwhile, it's the one that's left.
        if self.copied.is_some_and(|t| t.elapsed() < BETWEEN_PICTURES) {
            return Ok(Grab::Nothing);
        }
        let Some(frame) = self.take_waiting() else {
            return Ok(Grab::Nothing);
        };
        let copied = self.copy(&frame);
        let _ = frame.Close();
        match copied {
            Ok(true) => {
                self.copied = Some(Instant::now());
                Ok(Grab::New)
            }
            Ok(false) => Ok(Grab::Nothing),
            Err(e) => Err(CaptureError::Failed(format!("the picture couldn't be copied: {e}"))),
        }
    }

    fn picture(&self) -> Option<Frame<'_>> {
        if self.width == 0 || self.height == 0 {
            return None;
        }
        Frame::packed(self.width, self.height, &self.pixels).ok()
    }

    fn place(&self) -> Option<Place> {
        let (mut inside, mut corner) = (RECT::default(), POINT::default());
        // SAFETY: plain questions about windows; each call fills a struct
        // or a number above.
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                return None;
            }
            GetClientRect(self.hwnd, &mut inside).ok()?;
            if inside.right <= 0 || inside.bottom <= 0 || !ClientToScreen(self.hwnd, &mut corner).as_bool() {
                return None;
            }
            let (mut game, mut using) = (0u32, 0u32);
            GetWindowThreadProcessId(self.hwnd, Some(&mut game));
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut using));
            Some(Place {
                x: corner.x,
                y: corner.y,
                width: inside.right as u32,
                height: inside.bottom as u32,
                front: using != 0 && (using == game || using == GetCurrentProcessId()),
            })
        }
    }
}

impl Drop for WindowCapture {
    fn drop(&mut self) {
        let _ = self.pool.RemoveFrameArrived(self.arrived);
        let _ = self.session.Close();
        let _ = self.pool.Close();
        if let Some(frame) = self.take_waiting() {
            let _ = frame.Close();
        }
    }
}

/// A device on the graphics card, or the software one where there's none.
fn graphics_device() -> Result<(ID3D11Device, ID3D11DeviceContext), Error> {
    let mut last = Error::empty();
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let (mut device, mut context) = (None, None);
        // SAFETY: the two `Option`s receive the device and its context.
        let made = unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        };
        match (made, device, context) {
            (Ok(()), Some(device), Some(context)) => return Ok((device, context)),
            (Err(e), ..) => last = e,
            _ => {}
        }
    }
    Err(last)
}

fn same_format(texture: &ID3D11Texture2D, like: &D3D11_TEXTURE2D_DESC) -> bool {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: fills the struct.
    unsafe { texture.GetDesc(&mut desc) };
    desc.Format == like.Format
}

/// Where the inside of the window (without its title bar and borders) lies
/// in a picture of the whole window that is `whole` pixels big. `None`
/// while the window has no inside: minimised, or being closed.
fn inside_of(hwnd: HWND, whole: (u32, u32)) -> Option<D3D11_BOX> {
    let (mut client, mut frame, mut corner) = (RECT::default(), RECT::default(), POINT::default());
    // SAFETY: each call fills one of the structs above.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            return None;
        }
        GetClientRect(hwnd, &mut client).ok()?;
        // The picture starts at the window's visible frame, which isn't
        // where its rectangle starts: that includes an unseen border.
        let size = std::mem::size_of::<RECT>() as u32;
        DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut frame as *mut RECT as *mut c_void, size).ok()?;
        if !ClientToScreen(hwnd, &mut corner).as_bool() {
            return None;
        }
    }
    place_inside(whole, (corner.x - frame.left, corner.y - frame.top), (client.right, client.bottom))
}

/// The box `size` big that starts `offset` into a picture of `whole`
/// pixels, cut to what the picture has. `None` when nothing is left.
fn place_inside(whole: (u32, u32), offset: (i32, i32), size: (i32, i32)) -> Option<D3D11_BOX> {
    let (left, top) = (offset.0.max(0) as u32, offset.1.max(0) as u32);
    if size.0 <= 0 || size.1 <= 0 || left >= whole.0 || top >= whole.1 {
        return None;
    }
    let right = (left + size.0 as u32).min(whole.0);
    let bottom = (top + size.1 as u32).min(whole.1);
    Some(D3D11_BOX { left, top, front: 0, right, bottom, back: 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inside_sits_below_the_title_bar() {
        // A 1936x1119 window picture: 8 pixels of border, a 31 pixel title.
        let inside = place_inside((1936, 1119), (8, 31), (1920, 1080)).unwrap();
        assert_eq!((inside.left, inside.top, inside.right, inside.bottom), (8, 31, 1928, 1111));
        assert_eq!((inside.front, inside.back), (0, 1));
    }

    #[test]
    fn the_inside_is_cut_to_the_picture() {
        // The window grew since the picture was taken.
        let inside = place_inside((800, 600), (8, 31), (1920, 1080)).unwrap();
        assert_eq!((inside.left, inside.top, inside.right, inside.bottom), (8, 31, 800, 600));
        // A window without borders: the inside is the whole picture.
        let inside = place_inside((1280, 720), (0, 0), (1280, 720)).unwrap();
        assert_eq!((inside.left, inside.top, inside.right, inside.bottom), (0, 0, 1280, 720));
        // An offset that came out negative counts as none.
        let inside = place_inside((1280, 720), (-3, -2), (1280, 720)).unwrap();
        assert_eq!((inside.left, inside.top, inside.right, inside.bottom), (0, 0, 1280, 720));
    }

    #[test]
    fn no_inside_no_box() {
        assert!(place_inside((800, 600), (8, 31), (0, 0)).is_none());
        assert!(place_inside((800, 600), (800, 31), (100, 100)).is_none());
        assert!(place_inside((800, 600), (8, 600), (100, 100)).is_none());
    }

    #[test]
    fn a_windows_id_stands_for_its_handle_whatever_its_top_bit() {
        for raw in [0x3c058a_isize, 0x7fff_ffff, -0x7ff0_fedc, -2] {
            let hwnd = HWND(raw as *mut c_void);
            let id = id_of(hwnd);
            assert!(id <= u32::MAX as u64, "{id:#x} fits what a page can keep exactly");
            assert_eq!(window_of(id), hwnd, "{raw:#x}");
        }
    }

    #[test]
    fn our_own_windows_and_empty_handles_arent_listed() {
        // Whatever is on screen, the list must come back, and nothing in it
        // can be tiny or untitled.
        for window in list() {
            assert!(!window.title.trim().is_empty());
            assert!(window.minimized || (window.width >= SMALLEST as u32 && window.height >= SMALLEST as u32), "{window:?}");
        }
        assert!(matches!(open(0), Err(CaptureError::Closed)));
    }
}

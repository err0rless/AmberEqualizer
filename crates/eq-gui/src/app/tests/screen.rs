//! Draws the UI without a window, by means of the EGL library of the system.

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use eframe::egui::{Context, FullOutput, TexturesDelta};
use eframe::egui_glow::Painter;
use eframe::glow::{self, HasContext, PixelPackData};
use egui_kittest::TestRenderer;

type Handle = *mut c_void;

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> Handle;
    fn dlsym(library: Handle, name: *const c_char) -> Handle;
}

const NONE: i32 = 0x3038;

/// Finds a function of the library.
///
/// # Safety
/// `F` has to be the type of that function.
unsafe fn function<F: Copy>(library: Handle, name: &CStr) -> Option<F> {
    // SAFETY: the library is open. Function pointers have the size of any pointer.
    unsafe {
        let found = dlsym(library, name.as_ptr());
        (!found.is_null()).then(|| std::mem::transmute_copy(&found))
    }
}

/// Makes a context with a surface of that size current on this thread.
fn context([width, height]: [u32; 2]) -> Option<glow::Context> {
    type GetProc = unsafe extern "C" fn(*const c_char) -> Handle;
    type Display = unsafe extern "C" fn(u32, Handle, *const isize) -> Handle;
    type Initialize = unsafe extern "C" fn(Handle, *mut i32, *mut i32) -> u32;
    type BindApi = unsafe extern "C" fn(u32) -> u32;
    type Choose = unsafe extern "C" fn(Handle, *const i32, *mut Handle, i32, *mut i32) -> u32;
    type Surface = unsafe extern "C" fn(Handle, Handle, *const i32) -> Handle;
    type Create = unsafe extern "C" fn(Handle, Handle, Handle, *const i32) -> Handle;
    type Current = unsafe extern "C" fn(Handle, Handle, Handle, Handle) -> u32;
    // SAFETY: the types belong to the functions, all lists end with `NONE`, and every
    // handle is checked before it is used.
    unsafe {
        let library = dlopen(c"libEGL.so.1".as_ptr(), 2);
        if library.is_null() {
            return None;
        }
        let get_proc: GetProc = function(library, c"eglGetProcAddress")?;
        let display: Display = function(library, c"eglGetPlatformDisplay")?;
        // Of Mesa, needs neither a screen nor a graphics card.
        let display = display(0x31DD, std::ptr::null_mut(), std::ptr::null());
        let initialize: Initialize = function(library, c"eglInitialize")?;
        let bind_api: BindApi = function(library, c"eglBindAPI")?;
        let (mut major, mut minor) = (0, 0);
        if display.is_null() || initialize(display, &mut major, &mut minor) == 0 {
            return None;
        }
        bind_api(0x30A2);
        let wanted = [
            0x3033, 1, 0x3040, 8, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, NONE,
        ];
        let (mut config, mut count) = (std::ptr::null_mut(), 0);
        let choose: Choose = function(library, c"eglChooseConfig")?;
        if choose(display, wanted.as_ptr(), &mut config, 1, &mut count) == 0 || count == 0 {
            return None;
        }
        let size = [0x3057, width as i32, 0x3056, height as i32, NONE];
        let surface: Surface = function(library, c"eglCreatePbufferSurface")?;
        let surface = surface(display, config, size.as_ptr());
        let version = [0x3098, 3, 0x30FB, 3, 0x30FD, 1, NONE];
        let create: Create = function(library, c"eglCreateContext")?;
        let context = create(display, config, std::ptr::null_mut(), version.as_ptr());
        let current: Current = function(library, c"eglMakeCurrent")?;
        if surface.is_null()
            || context.is_null()
            || current(display, surface, surface, context) == 0
        {
            return None;
        }
        Some(glow::Context::from_loader_function(|name| {
            let name = CString::new(name).unwrap_or_default();
            get_proc(name.as_ptr()).cast_const()
        }))
    }
}

struct State {
    painter: Painter,
    size: [u32; 2],
    /// Since the last picture.
    textures: Vec<TexturesDelta>,
}

/// Can be shared with a test harness.
#[derive(Clone)]
pub struct Screen(Rc<RefCell<State>>);

impl TestRenderer for Screen {
    fn handle_delta(&mut self, delta: &TexturesDelta) {
        self.0.borrow_mut().textures.push(delta.clone());
    }
}

impl Screen {
    /// `None` if the system cannot do it.
    pub fn new(size: [u32; 2]) -> Option<Self> {
        let gl = Arc::new(context(size)?);
        let painter = Painter::new(gl, "", None, true).ok()?;
        Some(Self(Rc::new(RefCell::new(State {
            painter,
            size,
            textures: Vec::new(),
        }))))
    }

    pub fn gl(&self) -> Arc<glow::Context> {
        self.0.borrow().painter.gl().clone()
    }

    /// What eframe does while the window is minimized.
    pub fn draw_minimized(&self, ctx: &Context, output: &FullOutput) {
        let scale = output.pixels_per_point;
        let shapes = ctx.tessellate(output.shapes.clone(), scale);
        let painter = &mut self.0.borrow_mut().painter;
        painter.paint_primitives([0; 2], scale, &shapes);
    }

    /// Draws a frame, returns rows of RGBA from top to bottom.
    pub fn draw(&self, ctx: &Context, output: &FullOutput) -> Vec<u8> {
        let State {
            painter,
            size,
            textures,
        } = &mut *self.0.borrow_mut();
        let scale = output.pixels_per_point;
        let shapes = ctx.tessellate(output.shapes.clone(), scale);
        painter.clear(*size, [0.0, 0.0, 0.0, 1.0]);
        let mut delta = TexturesDelta::default();
        for next in textures.drain(..) {
            delta.append(next);
        }
        painter.paint_and_update_textures(*size, scale, &shapes, &delta);
        let [width, height] = *size;
        let row = width as usize * 4;
        let mut pixels = vec![0; row * height as usize];
        // SAFETY: the buffer has room for all pixels.
        unsafe {
            painter.gl().read_pixels(
                0,
                0,
                width as i32,
                height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                PixelPackData::Slice(Some(&mut pixels)),
            );
        }
        pixels.chunks_exact(row).rev().flatten().copied().collect()
    }

    pub fn save(&self, ctx: &Context, output: &FullOutput, path: &Path) {
        let size = self.0.borrow().size;
        std::fs::write(path, png(size, &self.draw(ctx, output))).unwrap();
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.painter.destroy();
    }
}

/// A PNG file without compression.
fn png([width, height]: [u32; 2], rgba: &[u8]) -> Vec<u8> {
    let mut crc_table = [0u32; 256];
    for (n, entry) in crc_table.iter_mut().enumerate() {
        *entry = (0..8).fold(n as u32, |c, _| (c >> 1) ^ (0xEDB8_8320 * (c & 1)));
    }
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8; 4], data: &[u8]| {
        file.extend((data.len() as u32).to_be_bytes());
        let start = file.len();
        file.extend(name);
        file.extend(data);
        let step = |c: u32, byte: &u8| crc_table[((c ^ *byte as u32) & 255) as usize] ^ (c >> 8);
        let crc = !file[start..].iter().fold(u32::MAX, step);
        file.extend(crc.to_be_bytes());
    };
    let mut header = [width.to_be_bytes(), height.to_be_bytes()].concat();
    header.extend([8, 2, 0, 0, 0]);
    chunk(b"IHDR", &header);
    let mut raw = Vec::new();
    for row in rgba.chunks_exact(width as usize * 4) {
        raw.push(0);
        raw.extend(row.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
    }
    let mut data = vec![0x78, 0x01];
    let mut blocks = raw.chunks(0xffff).peekable();
    while let Some(block) = blocks.next() {
        data.push(blocks.peek().is_none() as u8);
        data.extend((block.len() as u16).to_le_bytes());
        data.extend((!(block.len() as u16)).to_le_bytes());
        data.extend(block);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), byte| {
        let a = (a + *byte as u32) % 65521;
        (a, (b + a) % 65521)
    });
    data.extend((b << 16 | a).to_be_bytes());
    chunk(b"IDAT", &data);
    chunk(b"IEND", &[]);
    file
}

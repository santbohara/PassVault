//! Headless rendering for tests: draws a window with Slint's software renderer into memory, so screens can
//! be checked (and saved as PNG files to look at) without a display.
//!
//! Slint keeps its platform per thread, and Rust runs every test on its own thread, so each test calls
//! [`Headless::new`] once and gets a fresh, independent window.

use std::{path::Path, rc::Rc};

use slint::{
    PhysicalSize, PlatformError, Rgb8Pixel,
    platform::{
        Platform, WindowAdapter,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};

struct HeadlessPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

/// A window that is drawn into memory.
#[allow(missing_debug_implementations)]
pub struct Headless {
    window: Rc<MinimalSoftwareWindow>,
    size: (u32, u32),
}

/// A rendered picture.
#[derive(Debug, Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<Rgb8Pixel>,
}

impl Headless {
    /// Installs a headless platform on this thread. Call it before creating any component.
    ///
    /// # Panics
    /// If a platform was already installed on this thread.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone())))
            .expect("a platform is already set on this thread; use one Headless per test");
        window.set_size(PhysicalSize::new(width, height));
        Self {
            window,
            size: (width, height),
        }
    }

    /// Resizes the window.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.window.set_size(PhysicalSize::new(width, height));
        self.size = (width, height);
    }

    /// Lets timers and animations advance (they are driven by the real clock).
    pub fn tick(&self) {
        slint::platform::update_timers_and_animations();
    }

    /// Draws the window as it is now.
    #[must_use]
    pub fn render(&self) -> Picture {
        self.tick();
        let (width, height) = self.size;
        let mut pixels = vec![Rgb8Pixel::default(); (width * height) as usize];
        self.window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, width as usize);
        });
        Picture {
            width,
            height,
            pixels,
        }
    }

    /// The window, for sending it input events.
    #[must_use]
    pub fn window(&self) -> &Rc<MinimalSoftwareWindow> {
        &self.window
    }
}

impl Picture {
    /// The colour at a pixel, as `[r, g, b]`.
    #[must_use]
    pub fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let p = self.pixels[(y * self.width + x) as usize];
        [p.r, p.g, p.b]
    }

    /// How many distinct colours the picture holds; a blank window has one.
    #[must_use]
    pub fn distinct_colours(&self) -> usize {
        self.pixels
            .iter()
            .map(|p| (p.r, p.g, p.b))
            .collect::<std::collections::HashSet<_>>()
            .len()
    }

    /// Writes the picture as a PNG file.
    ///
    /// # Panics
    /// If the file cannot be written.
    pub fn save(&self, path: &Path) {
        let mut raw = Vec::with_capacity(self.pixels.len() * 3);
        for p in &self.pixels {
            raw.extend([p.r, p.g, p.b]);
        }
        let file = std::fs::File::create(path).expect("cannot create the screenshot file");
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), self.width, self.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(&raw))
            .expect("cannot write the screenshot");
    }

    /// Saves the picture as `<name>.png` in the folder named by `PASSVAULT_SCREENSHOTS`, if that variable
    /// is set. Tests call this so a person can look at what was drawn; nothing is written otherwise.
    pub fn save_for_review(&self, name: &str) {
        if let Some(dir) = std::env::var_os("PASSVAULT_SCREENSHOTS") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).expect("cannot create the screenshot folder");
            self.save(&dir.join(format!("{name}.png")));
        }
    }
}

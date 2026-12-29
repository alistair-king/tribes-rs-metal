//! A canvas that the worker draws on with WebGPU.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tribes_frame::Feed;
use tribes_gpu::{
    wgpu::{self, web_sys::OffscreenCanvas, CurrentSurfaceTexture},
    Renderer,
};

const MISSING: &str = "This browser can't draw the game: WebGPU is missing or switched off.";

pub struct Screen {
    canvas: OffscreenCanvas,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    renderer: Renderer,
    lost: Arc<AtomicBool>,
}
impl Screen {
    /// Fails with a text for the player.
    pub async fn open(canvas: OffscreenCanvas) -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let target = wgpu::SurfaceTarget::OffscreenCanvas(canvas.clone());
        let surface = instance.create_surface(target);
        let surface = surface.map_err(|_| MISSING)?;
        let adapter = instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            ..Default::default()
        });
        let adapter = adapter.await.map_err(|_| MISSING)?;
        let device = adapter.request_device(&Default::default()).await;
        let (device, queue) = device.map_err(|e| format!("The graphics card refused: {e}"))?;
        let lost = Arc::new(AtomicBool::new(false));
        let tell = lost.clone();
        device.set_device_lost_callback(move |why, text| {
            crate::worker::warn(&format!("The graphics card is lost: {why:?} {text}"));
            tell.store(true, Ordering::Relaxed);
        });
        let config = surface.get_default_config(&adapter, 1, 1);
        let config = config.ok_or("The graphics card can't draw on this page.")?;
        let renderer = Renderer::new(device.clone(), queue, config.format);
        Ok(Self {
            canvas,
            surface,
            config,
            device,
            renderer,
            lost,
        })
    }
    /// After a crash or an update of the driver, nothing that was loaded is left.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }
    /// Start again on the same canvas. The next feed has to have all pictures.
    pub async fn restore(&mut self) -> Result<(), String> {
        *self = Self::open(self.canvas.clone()).await?;
        Ok(())
    }
    /// For tests.
    pub fn lose(&self) {
        self.device.destroy();
    }
    pub fn draw(&mut self, feed: &mut Feed, size: [u32; 2]) {
        self.renderer.load(feed.take_new());
        if [self.config.width, self.config.height] != size {
            [self.config.width, self.config.height] = size;
            self.canvas.set_width(size[0]);
            self.canvas.set_height(size[1]);
            self.surface.configure(&self.device, &self.config);
        }
        let (CurrentSurfaceTexture::Success(picture) | CurrentSurfaceTexture::Suboptimal(picture)) =
            self.surface.get_current_texture()
        else {
            return;
        };
        let view = picture.texture.create_view(&Default::default());
        self.renderer.draw(feed, &view, size);
        self.renderer.present(picture);
    }
}

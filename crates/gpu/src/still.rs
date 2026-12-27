//! Pictures without a window or a browser, to compare them with Metal's.
use crate::{extent, texture, Renderer};
use std::{
    future::Future,
    io,
    pin::pin,
    task::{Context, Poll, Waker},
    time::Instant,
};
use tribes_frame::{Feed, Game, New, Picture};
use wgpu::{TextureFormat, TextureUsages};

/// Outside a browser these futures are ready at once.
fn now<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(value) = future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            return value;
        }
        std::thread::yield_now();
    }
}

/// The graphics card, for any number of pictures.
pub struct Still {
    device: wgpu::Device,
    queue: wgpu::Queue,
}
impl Still {
    pub fn new() -> io::Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = now(instance.request_adapter(&Default::default()));
        let adapter = adapter.map_err(io::Error::other)?;
        let device = now(adapter.request_device(&Default::default()));
        let (device, queue) = device.map_err(io::Error::other)?;
        Ok(Self { device, queue })
    }
    pub fn picture(&self, feed: &Feed, new: New, size: [u32; 2]) -> io::Result<Picture> {
        let format = TextureFormat::Rgba8Unorm;
        let mut renderer = Renderer::new(self.device.clone(), self.queue.clone(), format);
        let texture = texture(&self.device, format, size, [1, 1], TextureUsages::COPY_SRC);
        renderer.load(new);
        renderer.draw(feed, &texture.create_view(&Default::default()), size);
        self.read(&texture, size)
    }
    /// Run a game for some pictures that are `seconds` apart. For each, the result
    /// has the milliseconds of the game, of handing it over, and of waiting for
    /// the graphics card.
    pub fn time(
        &self,
        game: &mut dyn Game,
        seconds: f64,
        size: [u32; 2],
        count: usize,
    ) -> io::Result<Vec<[f64; 3]>> {
        let format = TextureFormat::Rgba8Unorm;
        let mut renderer = Renderer::new(self.device.clone(), self.queue.clone(), format);
        let texture = texture(&self.device, format, size, [1, 1], TextureUsages::COPY_SRC);
        let view = texture.create_view(&Default::default());
        let mut times = Vec::new();
        for _ in 0..count {
            let start = Instant::now();
            let feed = game.frame(seconds, size.map(|n| n as f32));
            let played = Instant::now();
            renderer.load(feed.take_new());
            renderer.draw(feed, &view, size);
            let handed = Instant::now();
            let waited = self.device.poll(wgpu::PollType::wait_indefinitely());
            waited.map_err(io::Error::other)?;
            let parts = [played - start, handed - played, handed.elapsed()];
            times.push(parts.map(|part| part.as_secs_f64() * 1000.));
        }
        Ok(times)
    }
    fn read(&self, texture: &wgpu::Texture, [width, height]: [u32; 2]) -> io::Result<Picture> {
        let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut commands = self.device.create_command_encoder(&Default::default());
        commands.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            extent([width, height]),
        );
        self.queue.submit([commands.finish()]);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |result| result.unwrap());
        let waited = self.device.poll(wgpu::PollType::wait_indefinitely());
        waited.map_err(io::Error::other)?;
        let bytes = buffer.slice(..).get_mapped_range();
        let bytes = bytes.map_err(io::Error::other)?;
        let mut pixels = Vec::new();
        for line in bytes.chunks_exact(row as usize) {
            pixels.extend(&line[..width as usize * 4]);
        }
        Ok(Picture {
            width,
            height,
            pixels,
        })
    }
}

//! Draws a `Feed` with wgpu: with WebGPU in a browser, and with Metal on a Mac
//! to compare it with the renderer in `tribes-mac`.
mod pictures;
mod pipelines;
#[cfg(not(target_family = "wasm"))]
mod still;

#[cfg(not(target_family = "wasm"))]
pub use still::Still;
pub use wgpu;

use pictures::Pictures;
use pipelines::Pipelines;
use std::collections::HashMap;
use tribes_frame::{Draw, Feed, New, Vertex, View, SHADES, SHADE_SIZE};
use wgpu::{BufferUsages, Device, Queue, TextureFormat, TextureUsages, TextureView};

const SAMPLES: u32 = 4;
const DEPTH: TextureFormat = TextureFormat::Depth32Float;
/// Every graphics card can find constants that start at a multiple of this.
const STEP: usize = 256;

/// Types that only hold numbers, without gaps between them.
trait Plain: Copy {}
impl Plain for Vertex {}
impl Plain for View {}
impl Plain for Draw {}
fn bytes<T: Plain>(items: &[T]) -> &[u8] {
    // SAFETY: `Plain` types have no gaps, so every byte has a value.
    unsafe { std::slice::from_raw_parts(items.as_ptr().cast(), size_of_val(items)) }
}
/// Where an item starts if each one starts at a multiple of `STEP`.
const fn start<T>(number: usize) -> usize {
    number * size_of::<T>().next_multiple_of(STEP)
}
fn spread<T: Plain>(items: &[T]) -> Vec<u8> {
    let mut all = vec![0; start::<T>(items.len())];
    for (i, item) in items.iter().enumerate() {
        all[start::<T>(i)..][..size_of::<T>()].copy_from_slice(bytes(std::slice::from_ref(item)));
    }
    all
}
const _: () = assert!(size_of::<Vertex>() == 44);
const _: () = assert!(size_of::<View>() == 672);
const _: () = assert!(size_of::<Draw>() == 112);

/// A buffer that is filled anew for every picture.
struct Moving {
    buffer: wgpu::Buffer,
    usage: BufferUsages,
}
impl Moving {
    fn new(device: &Device, usage: BufferUsages, size: u64) -> Self {
        let usage = usage | BufferUsages::COPY_DST;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        });
        Self { buffer, usage }
    }
    /// True if there is a new buffer, because the old one was too small.
    fn fill(&mut self, device: &Device, queue: &Queue, bytes: &[u8]) -> bool {
        let size = bytes.len() as u64;
        let grows = self.buffer.size() < size;
        if grows {
            *self = Self::new(device, self.usage, (size * 3 / 2).next_multiple_of(16));
        }
        queue.write_buffer(&self.buffer, 0, bytes);
        grows
    }
}

/// The views and draws of one pass, where the shader finds them.
struct Lists {
    views: Moving,
    draws: Moving,
    group: wgpu::BindGroup,
}
impl Lists {
    fn new(device: &Device, pipelines: &Pipelines) -> Self {
        let new = |size| Moving::new(device, BufferUsages::UNIFORM, size as u64);
        let (views, draws) = (new(start::<View>(1)), new(start::<Draw>(1)));
        let group = pipelines.lists(device, &views.buffer, &draws.buffer);
        Self {
            views,
            draws,
            group,
        }
    }
    fn fill(
        &mut self,
        device: &Device,
        queue: &Queue,
        pipelines: &Pipelines,
        views: &[View],
        draws: &[Draw],
    ) {
        let grown = [
            self.views.fill(device, queue, &spread(views)),
            self.draws.fill(device, queue, &spread(draws)),
        ];
        if grown.contains(&true) {
            self.group = pipelines.lists(device, &self.views.buffer, &self.draws.buffer);
        }
    }
}

/// What a pass draws into: samples that become a picture, and depths.
struct Target {
    size: [u32; 2],
    samples: TextureView,
    depth: TextureView,
}
impl Target {
    fn new(device: &Device, format: TextureFormat, size: [u32; 2]) -> Self {
        let new = |format| {
            let texture = texture(device, format, size, [1, SAMPLES], TextureUsages::empty());
            texture.create_view(&Default::default())
        };
        Self {
            size,
            samples: new(format),
            depth: new(DEPTH),
        }
    }
}
/// One to draw into, with so many smaller copies and samples.
fn texture(
    device: &Device,
    format: TextureFormat,
    size: [u32; 2],
    [mip_level_count, sample_count]: [u32; 2],
    usage: TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent(size),
        mip_level_count,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: usage | TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}
fn extent([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

pub struct Renderer {
    device: Device,
    queue: Queue,
    format: TextureFormat,
    pipelines: Pipelines,
    pictures: Pictures,
    buffers: HashMap<u32, wgpu::Buffer>,
    moving: Moving,
    lists: Lists,
    shade_lists: Lists,
    target: Option<Target>,
    /// Where shadows are drawn, once there are any.
    shades: Option<(Target, TextureView)>,
}
impl Renderer {
    /// `format` is that of the pictures that `draw` gets.
    pub fn new(device: Device, queue: Queue, format: TextureFormat) -> Self {
        let pipelines = Pipelines::new(&device, format);
        Self {
            pictures: Pictures::new(&device, &queue),
            moving: Moving::new(&device, BufferUsages::VERTEX, 1 << 16),
            lists: Lists::new(&device, &pipelines),
            shade_lists: Lists::new(&device, &pipelines),
            buffers: HashMap::new(),
            target: None,
            shades: None,
            pipelines,
            format,
            device,
            queue,
        }
    }
    /// Each picture and buffer comes only once, so this must see every feed,
    /// even one that isn't drawn.
    pub fn load(&mut self, new: New) {
        self.pictures.load(&self.device, &self.queue, new.pictures);
        for (number, vertices) in new.buffers {
            if vertices.is_empty() {
                self.buffers.remove(&number);
                continue;
            }
            let bytes = bytes(&vertices);
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: bytes.len() as u64,
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.queue.write_buffer(&buffer, 0, bytes);
            self.buffers.insert(number, buffer);
        }
    }
    /// Draw a feed into a picture of this size.
    pub fn draw(&mut self, feed: &Feed, result: &TextureView, size: [u32; 2]) {
        let Some(first) = feed.views().first() else {
            return;
        };
        let (device, queue) = (&self.device, &self.queue);
        self.moving.fill(device, queue, bytes(&feed.vertices));
        self.lists
            .fill(device, queue, &self.pipelines, feed.views(), &feed.draws);
        let mut commands = device.create_command_encoder(&Default::default());
        if !feed.shades.views().is_empty() {
            self.draw_shades(feed, &mut commands);
        }
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            self.target = Some(Target::new(&self.device, self.format, size));
        }
        let [r, g, b, _] = first.fog.map(f64::from);
        let target = self.target.as_ref().unwrap();
        let mut pass = begin(
            &mut commands,
            target,
            result,
            wgpu::Color { r, g, b, a: 1. },
        );
        self.pictures
            .prepare(&self.device, &self.pipelines, &feed.draws);
        self.encode(&mut pass, &self.lists, feed.views(), &feed.draws, size);
        drop(pass);
        self.queue.submit([commands.finish()]);
    }
    /// Show a picture of a window or a page that is done.
    pub fn present(&self, picture: wgpu::SurfaceTexture) {
        self.queue.present(picture);
    }
    fn draw_shades(&mut self, feed: &Feed, commands: &mut wgpu::CommandEncoder) {
        let size = [SHADE_SIZE as u32; 2];
        if self.shades.is_none() {
            let usage = TextureUsages::TEXTURE_BINDING;
            let texture = texture(&self.device, self.format, size, [1, 1], usage);
            let result = texture.create_view(&Default::default());
            self.pictures.set(SHADES, texture);
            let target = Target::new(&self.device, self.format, size);
            self.shades = Some((target, result));
        }
        let (views, draws) = (feed.shades.views(), feed.shades.draws());
        self.shade_lists
            .fill(&self.device, &self.queue, &self.pipelines, views, draws);
        self.pictures.prepare(&self.device, &self.pipelines, draws);
        let (target, result) = self.shades.as_ref().unwrap();
        // Metal starts from black without alpha too.
        let mut pass = begin(commands, target, result, wgpu::Color::TRANSPARENT);
        self.encode(&mut pass, &self.shade_lists, views, draws, size);
    }
    fn encode(
        &self,
        pass: &mut wgpu::RenderPass,
        lists: &Lists,
        views: &[View],
        draws: &[Draw],
        [width, height]: [u32; 2],
    ) {
        // What is set already doesn't have to be set again.
        let (mut shown, mut state, mut pictures, mut mesh, mut limits) =
            (None, None, None, None, None);
        let mut next = 0;
        while let Some(draw) = draws.get(next) {
            let i = next;
            let more = draws[i..].windows(2);
            next += 1 + more.take_while(|pair| goes_on(&pair[0], &pair[1])).count();
            let last = &draws[next - 1];
            let count = last.first + last.count - draw.first;
            let Some(view) = views.get(draw.view as usize) else {
                continue;
            };
            let buffer = match draw.buffer {
                0 => Some(&self.moving.buffer),
                number => self.buffers.get(&number),
            };
            let end = (u64::from(draw.first) + u64::from(count)) * size_of::<Vertex>() as u64;
            let Some(buffer) = buffer.filter(|b| count > 0 && end <= b.size()) else {
                continue;
            };
            let clip = match draw.clip {
                [.., right, _] if right <= 0. => [0, 0, width, height],
                [left, top, right, bottom] => {
                    let within = |at: f32, most: u32| (at.max(0.) as u32).min(most);
                    let (x, y) = (within(left, width), within(top, height));
                    let wide = within(right, width).saturating_sub(x);
                    [x, y, wide, within(bottom, height).saturating_sub(y)]
                }
            };
            let [x, y, wide, high] = clip;
            if wide == 0 || high == 0 {
                continue;
            }
            if shown.replace(draw.view) != Some(draw.view) {
                // Each view has its own part of the depth range.
                let count = views.len() as f32;
                let near = count - 1. - draw.view as f32;
                let [left, top, across, down] = view.area;
                pass.set_viewport(left, top, across, down, near / count, (near + 1.) / count);
            }
            let kind = pipelines::Kind::of(draw);
            if state.replace(kind) != Some(kind) {
                pass.set_pipeline(self.pipelines.get(kind));
            }
            let pair = (draw.texture, draw.light);
            if pictures.replace(pair) != Some(pair) {
                pass.set_bind_group(1, self.pictures.pair(pair), &[]);
            }
            if mesh.replace(draw.buffer) != Some(draw.buffer) {
                pass.set_vertex_buffer(0, buffer.slice(..));
            }
            if limits.replace(clip) != Some(clip) {
                pass.set_scissor_rect(x, y, wide, high);
            }
            let places = [start::<View>(draw.view as usize), start::<Draw>(i)];
            pass.set_bind_group(0, &lists.group, &places.map(|at| at as u32));
            pass.draw(draw.first..draw.first + count, 0..1);
        }
    }
}
/// Whether one draw can do both, such as two letters of a text. Each draw is a
/// few calls to the browser, which take longer than anything else here.
fn goes_on(a: &Draw, b: &Draw) -> bool {
    let look = |d: &Draw| (d.buffer, d.texture, d.light, d.mode, d.blend, d.view);
    a.first.checked_add(a.count) == Some(b.first)
        && look(a) == look(b)
        && (a.color, a.place, a.clip) == (b.color, b.place, b.clip)
}
fn begin<'a>(
    commands: &'a mut wgpu::CommandEncoder,
    target: &Target,
    result: &TextureView,
    color: wgpu::Color,
) -> wgpu::RenderPass<'a> {
    commands.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &target.samples,
            depth_slice: None,
            resolve_target: Some(result),
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(color),
                store: wgpu::StoreOp::Discard,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &target.depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.),
                store: wgpu::StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}

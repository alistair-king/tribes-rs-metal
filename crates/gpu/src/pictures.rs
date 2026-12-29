//! Pictures on the graphics card, with smaller copies for things far away.
use crate::{
    extent,
    pipelines::{bind, Pipelines},
    texture,
};
use std::collections::HashMap;
use tribes_frame::{Draw, Picture};
use wgpu::{Device, Queue, TextureFormat, TextureUsages};

const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
/// So many pictures go to the graphics card together. Each smaller copy is a
/// pass, and with thousands of them at once wgpu says that the card is lost.
const TOGETHER: usize = 64;

/// WebGPU doesn't make the smaller copies by itself.
struct Halver {
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}
impl Halver {
    fn new(device: &Device) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("mips.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("corner"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("pixel"),
                compilation_options: Default::default(),
                targets: &[Some(FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { pipeline, sampler }
    }
    fn fill(&self, device: &Device, commands: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) {
        let view = |level| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        for level in 1..texture.mip_level_count() {
            let from = [
                wgpu::BindingResource::Sampler(&self.sampler),
                wgpu::BindingResource::TextureView(&view(level - 1)),
            ];
            let from = bind(device, &self.pipeline.get_bind_group_layout(0), &from);
            let mut pass = commands.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view(level),
                    depth_slice: None,
                    resolve_target: None,
                    ops: Default::default(),
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &from, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

pub struct Pictures {
    halver: Halver,
    white: wgpu::TextureView,
    all: HashMap<u32, wgpu::TextureView>,
    /// A picture and its light, as draws use them.
    pairs: HashMap<(u32, u32), wgpu::BindGroup>,
}
impl Pictures {
    pub fn new(device: &Device, queue: &Queue) -> Self {
        let white = Picture {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        Self {
            halver: Halver::new(device),
            white: upload(device, queue, &white).create_view(&Default::default()),
            all: HashMap::new(),
            pairs: HashMap::new(),
        }
    }
    pub fn load(&mut self, device: &Device, queue: &Queue, new: Vec<(u32, Picture)>) {
        for group in new.chunks(TOGETHER) {
            let mut commands = device.create_command_encoder(&Default::default());
            for (number, picture) in group {
                if picture.width == 0 {
                    self.all.remove(number);
                    self.forget_pairs(*number);
                    continue;
                }
                let texture = upload(device, queue, picture);
                self.halver.fill(device, &mut commands, &texture);
                self.set(*number, texture);
            }
            queue.submit([commands.finish()]);
        }
    }
    pub fn set(&mut self, number: u32, texture: wgpu::Texture) {
        self.all
            .insert(number, texture.create_view(&Default::default()));
        self.forget_pairs(number);
    }
    fn forget_pairs(&mut self, number: u32) {
        self.pairs
            .retain(|(picture, light), _| *picture != number && *light != number);
    }
    /// Make sure that `pair` has everything for these.
    pub fn prepare(&mut self, device: &Device, pipelines: &Pipelines, draws: &[Draw]) {
        for draw in draws {
            let (all, white) = (&self.all, &self.white);
            let pair = (draw.texture, draw.light);
            self.pairs.entry(pair).or_insert_with(|| {
                let views = [pair.0, pair.1].map(|number| all.get(&number).unwrap_or(white));
                pipelines.pictures(device, views)
            });
        }
    }
    pub fn pair(&self, pair: (u32, u32)) -> &wgpu::BindGroup {
        &self.pairs[&pair]
    }
}
fn upload(device: &Device, queue: &Queue, picture: &Picture) -> wgpu::Texture {
    let size = [picture.width, picture.height];
    let levels = match size {
        [1, _] | [_, 1] => 1,
        [width, height] => width.max(height).ilog2() + 1,
    };
    let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    let texture = texture(device, FORMAT, size, [levels, 1], usage);
    queue.write_texture(
        texture.as_image_copy(),
        &picture.pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0] * 4),
            rows_per_image: None,
        },
        extent(size),
    );
    texture
}

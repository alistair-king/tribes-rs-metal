//! How draws are blended, hidden and culled. All kinds are made at the start,
//! because making one later would hold up a picture.
use crate::{DEPTH, SAMPLES};
use std::collections::HashMap;
use tribes_frame::{mode, Blend, Draw, Vertex, View};
use wgpu::{
    BindGroupLayout, BindingType, BlendFactor, CompareFunction, Device, ShaderStages, TextureFormat,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Depth {
    Any,
    /// The same with depths written, for what isn't see-through.
    NearerAndKeep,
    Nearer,
    Same,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Kind {
    blend: u32,
    depth: Depth,
    two_sided: bool,
}
impl Kind {
    pub fn of(draw: &Draw) -> Self {
        let has = |bits| draw.mode & bits != 0;
        let depth = if has(mode::SCREEN | mode::ON_TOP) {
            Depth::Any
        } else if has(mode::SAME_DEPTH) {
            Depth::Same
        } else if has(mode::NO_DEPTH) || draw.blend != Blend::Opaque {
            Depth::Nearer
        } else {
            Depth::NearerAndKeep
        };
        Self {
            blend: draw.blend as u32,
            depth,
            two_sided: has(mode::TWO_SIDED | mode::SCREEN),
        }
    }
}

const BLENDS: [Blend; 4] = [
    Blend::Opaque,
    Blend::Alpha,
    Blend::Additive,
    Blend::Subtractive,
];
fn blending(blend: Blend) -> Option<wgpu::BlendState> {
    let (from, to) = match blend {
        Blend::Opaque => return None,
        Blend::Alpha => (BlendFactor::SrcAlpha, BlendFactor::OneMinusSrcAlpha),
        Blend::Additive => (BlendFactor::SrcAlpha, BlendFactor::One),
        Blend::Subtractive => (BlendFactor::Zero, BlendFactor::OneMinusSrc),
    };
    let add = |src_factor, dst_factor| wgpu::BlendComponent {
        src_factor,
        dst_factor,
        operation: wgpu::BlendOperation::Add,
    };
    Some(wgpu::BlendState {
        color: add(from, to),
        alpha: add(BlendFactor::Zero, BlendFactor::One),
    })
}

pub struct Pipelines {
    all: HashMap<Kind, wgpu::RenderPipeline>,
    lists: BindGroupLayout,
    pictures: BindGroupLayout,
    tiled: wgpu::Sampler,
    edge: wgpu::Sampler,
}
impl Pipelines {
    pub fn new(device: &Device, format: TextureFormat) -> Self {
        let layout = |entries: &[(ShaderStages, BindingType)]| {
            let entries = entries.iter().enumerate();
            let entries = entries.map(|(i, (visibility, ty))| wgpu::BindGroupLayoutEntry {
                binding: i as u32,
                visibility: *visibility,
                ty: *ty,
                count: None,
            });
            let entries: Vec<_> = entries.collect();
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &entries,
            })
        };
        let one = |size| BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: true,
            min_binding_size: wgpu::BufferSize::new(size as u64),
        };
        let sampler = BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let picture = BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let (both, pixels) = (ShaderStages::VERTEX_FRAGMENT, ShaderStages::FRAGMENT);
        let lists = layout(&[
            (both, one(size_of::<View>())),
            (both, one(size_of::<Draw>())),
            (pixels, sampler),
            (pixels, sampler),
        ]);
        let pictures = layout(&[(pixels, picture), (pixels, picture)]);
        let whole = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&lists), Some(&pictures)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("scene.wgsl"));
        let depths = [Depth::Any, Depth::NearerAndKeep, Depth::Nearer, Depth::Same];
        let kinds = BLENDS.into_iter().flat_map(|blend| {
            depths
                .into_iter()
                .flat_map(move |depth| [false, true].map(|two_sided| (blend, depth, two_sided)))
        });
        // Only what isn't see-through hides others.
        let kinds = kinds.filter(|k| k.0 == Blend::Opaque || k.1 != Depth::NearerAndKeep);
        let all = kinds.map(|(blend, depth, two_sided)| {
            let kind = Kind {
                blend: blend as u32,
                depth,
                two_sided,
            };
            (kind, make(device, &whole, &shader, format, kind, blend))
        });
        Self {
            all: all.collect(),
            tiled: device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: 8,
                ..Default::default()
            }),
            edge: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            lists,
            pictures,
        }
    }
    pub fn get(&self, kind: Kind) -> &wgpu::RenderPipeline {
        &self.all[&kind]
    }
    /// Each draw picks its view and itself by where they start.
    pub fn lists(
        &self,
        device: &Device,
        views: &wgpu::Buffer,
        draws: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let one = |buffer, size| {
            wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: 0,
                size: wgpu::BufferSize::new(size as u64),
            })
        };
        bind(
            device,
            &self.lists,
            &[
                one(views, size_of::<View>()),
                one(draws, size_of::<Draw>()),
                wgpu::BindingResource::Sampler(&self.tiled),
                wgpu::BindingResource::Sampler(&self.edge),
            ],
        )
    }
    pub fn pictures(&self, device: &Device, pair: [&wgpu::TextureView; 2]) -> wgpu::BindGroup {
        let pair = pair.map(wgpu::BindingResource::TextureView);
        bind(device, &self.pictures, &pair)
    }
}
pub fn bind(
    device: &Device,
    layout: &BindGroupLayout,
    resources: &[wgpu::BindingResource],
) -> wgpu::BindGroup {
    let entries = resources.iter().enumerate();
    let entries = entries.map(|(i, resource)| wgpu::BindGroupEntry {
        binding: i as u32,
        resource: resource.clone(),
    });
    let entries: Vec<_> = entries.collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    })
}
fn make(
    device: &Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    format: TextureFormat,
    kind: Kind,
    blend: Blend,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("corner"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x2, 4 => Unorm8x4
                ],
            })],
        },
        primitive: wgpu::PrimitiveState {
            front_face: wgpu::FrontFace::Cw,
            cull_mode: (!kind.two_sided).then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(kind.depth == Depth::NearerAndKeep),
            depth_compare: Some(match kind.depth {
                Depth::Any => CompareFunction::Always,
                Depth::Nearer | Depth::NearerAndKeep => CompareFunction::LessEqual,
                Depth::Same => CompareFunction::Equal,
            }),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: SAMPLES,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("pixel"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: blending(blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

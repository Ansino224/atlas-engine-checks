//! Compute pipelines and dispatches.

use atlas_core::{err, Result};

use crate::errors::VALIDATION;
use crate::{BindGroup, BindLayout, Frame, Gpu, Shader};

/// A compute pipeline.
pub struct ComputePipeline {
    pub(crate) pipeline: wgpu::ComputePipeline,
}

/// A compute pass being recorded.
pub struct ComputePass<'a> {
    pass: wgpu::ComputePass<'a>,
}

impl Gpu {
    /// Creates a compute pipeline from one entry point of a shader. `layouts` are the bind group
    /// layouts of groups `0..`.
    ///
    /// # Errors
    /// `ATL-RHI-0005` if the graphics API rejects the description (a missing entry point, a
    /// binding that the shader declares and the layouts do not).
    pub fn create_compute_pipeline(
        &self,
        label: &str,
        shader: &Shader,
        entry: &str,
        layouts: &[&BindLayout],
    ) -> Result<ComputePipeline> {
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let groups: Vec<Option<&wgpu::BindGroupLayout>> =
            layouts.iter().map(|l| Some(&l.layout)).collect();
        let layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &groups,
                immediate_size: 0,
            });
        let turn = self.pipeline_turn();
        let pipeline = self
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                module: &shader.module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });
        drop(turn);
        match pollster::block_on(scope.pop()) {
            Some(error) => Err(err!(VALIDATION, message = error)),
            None => Ok(ComputePipeline { pipeline }),
        }
    }
}

impl Frame {
    /// Begins a compute pass; the pass ends when the returned value is dropped.
    pub fn compute_pass(&mut self) -> ComputePass<'_> {
        ComputePass {
            pass: self
                .encoder
                .begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: None,
                    timestamp_writes: None,
                })
                .forget_lifetime(),
        }
    }
}

impl ComputePass<'_> {
    /// Selects the pipeline for the next dispatches.
    pub fn set_pipeline(&mut self, pipeline: &ComputePipeline) {
        self.pass.set_pipeline(&pipeline.pipeline);
    }

    /// Binds a group at `slot`.
    pub fn set_bind_group(&mut self, slot: u32, group: &BindGroup) {
        self.pass.set_bind_group(slot, &group.group, &[]);
    }

    /// Runs `x * y * z` workgroups.
    pub fn dispatch(&mut self, x: u32, y: u32, z: u32) {
        self.pass.dispatch_workgroups(x, y, z);
    }
}

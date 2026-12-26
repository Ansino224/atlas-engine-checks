//! Mip levels and the sampler description (gpu-interface-v1 GI-2): every level written and
//! sampled at the size it is drawn, levels and sizes checked before the graphics API, and the
//! anisotropy clamped to what WebGPU allows. GPU tests skip without an adapter.

use crate::feature_tests::{draw, gpu, pixels, target, texture_layout, BLUE, GREEN, RED, RGBA};
use crate::{
    mip_level_count, AddressMode, BlendMode, FilterMode, Resource, SamplerDesc, TextureUsage,
    MAX_ANISOTROPY,
};

#[test]
fn the_level_count_halves_down_to_one_texel() {
    assert_eq!(mip_level_count(1, 1), 1);
    assert_eq!(mip_level_count(4, 4), 3);
    assert_eq!(mip_level_count(5, 3), 3);
    assert_eq!(mip_level_count(16_384, 2), 15);
    assert_eq!(mip_level_count(0, 8), 0);
}

#[test]
fn each_level_is_sampled_where_the_texture_is_drawn_at_its_size() {
    let Some(gpu) = gpu() else { return };
    let texture = gpu
        .create_texture_levels("mipped", (4, 4), RGBA, TextureUsage::SAMPLED, 3)
        .unwrap();
    assert_eq!(texture.mip_levels(), 3);
    for (level, (side, texel)) in [(4_usize, RED), (2, GREEN), (1, BLUE)].iter().enumerate() {
        let data = texel.repeat(side * side);
        gpu.write_texture_level(&texture, u32::try_from(level).unwrap(), &data)
            .unwrap();
    }
    let sampler = gpu.create_sampler(&SamplerDesc::new(FilterMode::Linear, AddressMode::Clamp));
    let layout = texture_layout(&gpu);
    let group = gpu
        .create_bind_group_for(
            &layout,
            &[Resource::Texture(&texture), Resource::Sampler(&sampler)],
        )
        .unwrap();
    // The whole texture over `side` pixels: 4 / side texels per pixel, so level log2(4 / side).
    for (side, want) in [(4_u32, RED), (2, GREEN), (1, BLUE)] {
        let out = target(&gpu, side, side);
        let fragment = format!(
            "
        @group(0) @binding(0) var t: texture_2d<f32>;
        @group(0) @binding(1) var s: sampler;
        @fragment fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {{
            return textureSample(t, s, p.xy / {side}.0);
        }}"
        );
        draw(
            &gpu,
            &fragment,
            Some(&layout),
            Some(&group),
            &out,
            [0.0; 4],
            BlendMode::Opaque,
        );
        let image = pixels(&gpu.read_texture(&out).unwrap());
        assert!(image.iter().all(|p| *p == want), "{side}: {image:?}");
    }
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn levels_and_their_sizes_are_checked_before_the_graphics_api() {
    let Some(gpu) = gpu() else { return };
    let code = |e: atlas_core::AtlasError| e.code().to_string();
    let usage = TextureUsage::SAMPLED;
    for levels in [0, 4] {
        let refused = gpu.create_texture_levels("bad", (4, 4), RGBA, usage, levels);
        assert_eq!(refused.err().map(code).as_deref(), Some("ATL-RHI-0009"));
    }
    let texture = gpu
        .create_texture_levels("mipped", (4, 2), RGBA, usage, 3)
        .unwrap();
    // Level 1 is 2 by 1, level 2 is 1 by 1; a level past the chain or a wrong length fails.
    assert!(gpu.write_texture_level(&texture, 1, &[0; 8]).is_ok());
    assert!(gpu.write_texture_level(&texture, 2, &[0; 4]).is_ok());
    let short = gpu.write_texture_level(&texture, 1, &[0; 4]).unwrap_err();
    assert_eq!(code(short), "ATL-RHI-0007");
    let past = gpu.write_texture_level(&texture, 3, &[0; 4]).unwrap_err();
    assert_eq!(code(past), "ATL-RHI-0009");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn anisotropy_is_clamped_and_needs_every_filter_linear() {
    let mut desc = SamplerDesc {
        anisotropy: 40,
        ..SamplerDesc::default()
    };
    assert_eq!(desc.anisotropy_used(), u16::from(MAX_ANISOTROPY));
    desc.anisotropy = 0;
    assert_eq!(desc.anisotropy_used(), 1);
    desc.anisotropy = 8;
    assert_eq!(desc.anisotropy_used(), 8);
    for nearest in 0..3 {
        let mut d = desc;
        let filter = [&mut d.mag_filter, &mut d.min_filter, &mut d.mip_filter];
        *filter.into_iter().nth(nearest).unwrap() = FilterMode::Nearest;
        assert_eq!(d.anisotropy_used(), 1, "filter {nearest}");
    }
    let Some(gpu) = gpu() else { return };
    let _ = gpu.create_sampler(&SamplerDesc {
        anisotropy: MAX_ANISOTROPY,
        ..SamplerDesc::default()
    });
    assert!(
        gpu.take_errors().is_empty(),
        "a valid sampler on every device"
    );
}

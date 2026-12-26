//! Which graphics driver draws the window, and how to live with the broken ones.
//!
//! A driver that crashes takes the app with it, and nothing in here could catch that. So the
//! app stays away from the ones known to do it. PhotoCraft met all of these on users' machines, with
//! the same interface library.

use std::sync::Arc;

use eframe::egui_wgpu::WgpuSetup;
use eframe::wgpu;
use egui::{Color32, FullOutput, ImageData, TexturesDelta};

/// Choose the way to the graphics card. Call it before the window opens.
///
/// By default every way the system has is tried, and trying Vulkan loads the Vulkan drivers of all
/// cards in the computer. Intel's for Windows (`igvk64.dll`) crashes right there, and one from late
/// 2025 still did. OpenGL can freeze the app when the keyboard layout changes. Windows 10 and 11 always
/// have DirectX 12, on the processor if the card cannot do it, so there it is the only one.
///
/// `WGPU_BACKEND` (`vulkan`, `dx12`, `gl`) still picks another.
pub fn configure(setup: &mut WgpuSetup) {
    configure_for(setup, cfg!(windows));
}

fn configure_for(setup: &mut WgpuSetup, windows: bool) {
    let WgpuSetup::CreateNew(new) = setup else { return };
    if windows {
        let instance = &mut new.instance_descriptor;
        instance.backends = wgpu::Backends::from_env().unwrap_or(wgpu::Backends::DX12);
        // Windows' own compiler. The default takes any `dxcompiler.dll` on the PATH, and one that
        // another program left there can crash the app as well.
        instance.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::from_env().unwrap_or(wgpu::Dx12Compiler::Fxc);
    }
}

/// Note which card draws, and work around it if it needs that. Call it once the window is there.
pub fn adapt(ctx: &egui::Context, card: &wgpu::AdapterInfo) {
    log::info!("drawing with {} through {:?}, driver {} {}", card.name, card.backend, card.driver, card.driver_info);
    if loses_clear_texels(card) {
        ctx.add_plugin(NoClearTexels);
    }
}

/// Intel Iris Xe through DirectX 12 shows leftovers of other pictures where a new texture is fully
/// transparent (gfx-rs/wgpu#3552): colored blocks around icons and in brush previews.
fn loses_clear_texels(card: &wgpu::AdapterInfo) -> bool {
    card.backend == wgpu::Backend::Dx12 && card.name.contains("Iris(R) Xe")
}

/// Black at 1/255, which nobody can tell from transparent.
const NEARLY_CLEAR: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 1);

/// Keeps fully transparent pixels out of everything sent to the graphics card.
struct NoClearTexels;

impl egui::Plugin for NoClearTexels {
    fn debug_name(&self) -> &'static str {
        "NoClearTexels"
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut FullOutput) {
        fill_clear_texels(&mut output.textures_delta);
    }
}

fn fill_clear_texels(textures: &mut TexturesDelta) {
    for change in textures.set.values_mut().flatten() {
        let ImageData::Color(image) = &mut change.image;
        if image.pixels.contains(&Color32::TRANSPARENT) {
            for p in Arc::make_mut(image).pixels.iter_mut().filter(|p| **p == Color32::TRANSPARENT) {
                *p = NEARLY_CLEAR;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{ColorImage, TextureOptions};

    #[test]
    fn windows_never_touches_the_vulkan_drivers() {
        if std::env::var_os("WGPU_BACKEND").is_some() || std::env::var_os("WGPU_DX12_COMPILER").is_some() {
            return;
        }
        let chosen = |windows| {
            let mut setup = eframe::NativeOptions::default().wgpu_options.wgpu_setup;
            configure_for(&mut setup, windows);
            let WgpuSetup::CreateNew(new) = setup else { panic!("eframe makes the device") };
            new.instance_descriptor
        };
        let windows = chosen(true);
        assert_eq!(windows.backends, wgpu::Backends::DX12);
        assert!(matches!(windows.backend_options.dx12.shader_compiler, wgpu::Dx12Compiler::Fxc));
        assert!(chosen(false).backends.contains(wgpu::Backends::VULKAN | wgpu::Backends::METAL));
    }

    /// The pixels of a new picture as they leave for the graphics card.
    fn sent(name: &str, backend: wgpu::Backend, pixels: [Color32; 3]) -> Vec<Color32> {
        let ctx = egui::Context::default();
        adapt(&ctx, &wgpu::AdapterInfo { name: name.into(), ..wgpu::AdapterInfo::new(wgpu::DeviceType::IntegratedGpu, backend) });
        let mut id = None;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let tex = ui.ctx().load_texture("t", ColorImage::new([3, 1], pixels.to_vec()), TextureOptions::LINEAR);
            ui.image((tex.id(), egui::vec2(3.0, 1.0)));
            id = Some(tex.id());
        });
        let ImageData::Color(image) = &out.textures_delta.set[&id.unwrap()][0].image;
        let pixels = image.pixels.clone();
        out.textures_delta.clear();
        pixels
    }

    #[test]
    fn iris_xe_gets_no_clear_texels_and_others_get_what_was_painted() {
        use wgpu::Backend::{Dx12, Vulkan};
        let faint = Color32::from_rgba_premultiplied(1, 1, 1, 2);
        let px = [Color32::TRANSPARENT, faint, Color32::RED];
        assert_eq!(sent("Intel(R) Iris(R) Xe Graphics", Dx12, px), [NEARLY_CLEAR, faint, Color32::RED]);
        assert_eq!(sent("Intel(R) Iris(R) Xe Graphics", Vulkan, px), px);
        assert_eq!(sent("Intel(R) UHD Graphics 620", Dx12, px), px);
    }
}

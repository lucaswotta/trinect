//! The ways to draw the window, tried in turn at start. wgpu takes the
//! adapter it prefers, and a driver it picks but cannot use ends the run
//! with an error or a panic before the app exists: without another way to
//! draw, the app closes with no window at all.

/// One way to draw the window, in the order of [`ORDER`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer {
    /// wgpu on the adapter it prefers. On Windows through DX12 alone: asked
    /// for every backend, wgpu loads the Vulkan drivers first and prefers
    /// them, and one that fails without an error or a panic leaves no
    /// chance for the next renderer. `WGPU_BACKEND` names another backend.
    Wgpu,
    /// Windows' software rasterizer through DX12. Every Windows 10 and 11
    /// has it, so it works without a usable GPU driver, as over Remote
    /// Desktop or with the basic display driver.
    #[cfg(windows)]
    Warp,
    /// OpenGL 2 through glow, below what wgpu asks of a GPU.
    Glow,
}

#[cfg(windows)]
pub const ORDER: &[Renderer] = &[Renderer::Wgpu, Renderer::Warp, Renderer::Glow];
#[cfg(not(windows))]
pub const ORDER: &[Renderer] = &[Renderer::Wgpu, Renderer::Glow];

impl Renderer {
    pub fn apply(self, options: &mut eframe::NativeOptions) {
        match self {
            Self::Wgpu => {
                options.renderer = eframe::Renderer::Wgpu;
                #[cfg(windows)]
                {
                    use eframe::egui_wgpu::{self, wgpu};
                    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
                    setup.instance_descriptor.backends =
                        wgpu::Backends::from_env().unwrap_or(wgpu::Backends::DX12);
                    options.wgpu_options.wgpu_setup = egui_wgpu::WgpuSetup::CreateNew(setup);
                }
            }
            #[cfg(windows)]
            Self::Warp => {
                use eframe::egui_wgpu::{self, wgpu};
                options.renderer = eframe::Renderer::Wgpu;
                let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
                setup.instance_descriptor.backends = wgpu::Backends::DX12;
                let pick_warp = |adapters: &[wgpu::Adapter], _: Option<&wgpu::Surface<'_>>| {
                    adapters
                        .iter()
                        .find(|adapter| adapter.get_info().device_type == wgpu::DeviceType::Cpu)
                        .cloned()
                        .ok_or_else(|| "WARP".to_owned())
                };
                setup.native_adapter_selector = Some(std::sync::Arc::new(pick_warp));
                options.wgpu_options.wgpu_setup = egui_wgpu::WgpuSetup::CreateNew(setup);
            }
            Self::Glow => options.renderer = eframe::Renderer::Glow,
        }
    }
}

/// What drew the first frame, for the log a user attaches to a report.
pub fn describe(cc: &eframe::CreationContext) -> String {
    if let Some(state) = &cc.wgpu_render_state {
        let info = state.adapter.get_info();
        return format!(
            "wgpu {:?} {} ({:?}) {} {}",
            info.backend, info.name, info.device_type, info.driver, info.driver_info
        );
    }
    if cc.gl.is_some() {
        return "glow".to_owned();
    }
    "unknown".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgpu_as_it_picks_comes_first_and_glow_last() {
        assert_eq!(ORDER.first(), Some(&Renderer::Wgpu));
        assert_eq!(ORDER.last(), Some(&Renderer::Glow));
    }

    #[cfg(windows)]
    #[test]
    fn warp_keeps_wgpu_on_dx12_with_its_own_adapter_choice() {
        use eframe::egui_wgpu::{self, wgpu};
        let mut options = eframe::NativeOptions::default();
        Renderer::Warp.apply(&mut options);
        assert_eq!(options.renderer, eframe::Renderer::Wgpu);
        let egui_wgpu::WgpuSetup::CreateNew(setup) = &options.wgpu_options.wgpu_setup else {
            panic!("WARP creates its own wgpu setup");
        };
        assert_eq!(setup.instance_descriptor.backends, wgpu::Backends::DX12);
        assert!(setup.native_adapter_selector.is_some());
    }

    #[cfg(windows)]
    #[test]
    fn no_renderer_asks_windows_for_vulkan() {
        use eframe::egui_wgpu::{self, wgpu};
        for renderer in ORDER {
            let mut options = eframe::NativeOptions::default();
            renderer.apply(&mut options);
            if options.renderer != eframe::Renderer::Wgpu {
                continue;
            }
            let egui_wgpu::WgpuSetup::CreateNew(setup) = &options.wgpu_options.wgpu_setup else {
                panic!("{renderer:?} creates its own wgpu setup");
            };
            assert_eq!(setup.instance_descriptor.backends, wgpu::Backends::DX12, "{renderer:?}");
        }
    }

    #[test]
    fn glow_switches_the_renderer() {
        let mut options = eframe::NativeOptions::default();
        Renderer::Glow.apply(&mut options);
        assert_eq!(options.renderer, eframe::Renderer::Glow);
    }
}

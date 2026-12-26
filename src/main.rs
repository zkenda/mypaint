#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use mypaint::app::{App, Start};

fn main() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,mypaint=info")).init();
    let began = std::time::Instant::now();
    let file = std::env::args_os().nth(1).map(std::path::PathBuf::from).filter(|f| f.exists());
    // The painting loads while the window and the graphics card get ready.
    let start = std::thread::spawn(move || Start::load(mypaint::storage::data_dir(), file));
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MyPaint")
            .with_app_id("mypaint")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([760.0, 520.0])
            .with_maximized(true)
            .with_drag_and_drop(true),
        persist_window: false,
        // Short strokes on soft gradients would show the dither pattern.
        dithering: false,
        ..Default::default()
    };
    options.wgpu_options.surface = eframe::egui_wgpu::SurfaceConfig::LOW_LATENCY;
    mypaint::graphics::configure(&mut options.wgpu_options.wgpu_setup);
    eframe::run_native(
        "MyPaint",
        options,
        Box::new(move |cc| {
            let start = start.join().map_err(|_| "the painting could not be loaded")?;
            let app = App::new(cc, start);
            log::info!("ready after {} ms", began.elapsed().as_millis());
            Ok(Box::new(app))
        }),
    )
}

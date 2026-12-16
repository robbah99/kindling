#![cfg_attr(windows, windows_subsystem = "windows")]
#![allow(clippy::chunks_exact_to_as_chunks, clippy::type_complexity)]
//! Kindling: desktop app for the Atomic AmpliFire 6 / 12 (and AF3, original). Unofficial.

mod app;
mod cache;
mod widgets;
mod worker;

/// Window size; KINDLING_SIZE=WxH overrides it (used for screenshots).
fn size() -> [f32; 2] {
    std::env::var("KINDLING_SIZE")
        .ok()
        .and_then(|s| s.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?])))
        .unwrap_or([1440.0, 900.0])
}

/// The window icon, from the same artwork as the .exe and Linux icons.
fn icon() -> eframe::egui::IconData {
    let mut dec = png::Decoder::new(std::io::Cursor::new(include_bytes!("../../../assets/icon/icon-256.png")));
    dec.set_transformations(png::Transformations::EXPAND);
    let mut reader = dec.read_info().expect("icon png");
    let mut rgba = vec![0; reader.output_buffer_size().expect("icon size")];
    let info = reader.next_frame(&mut rgba).expect("icon frame");
    rgba.truncate(info.buffer_size());
    eframe::egui::IconData { rgba, width: info.width, height: info.height }
}

fn main() -> eframe::Result {
    // OpenGL on Windows: the default (wgpu on Direct3D 12) needs newer drivers and fails
    // under Wine and on some older PCs. KINDLING_RENDERER=wgpu|glow overrides.
    let renderer = match std::env::var("KINDLING_RENDERER").as_deref() {
        Ok("glow") => eframe::Renderer::Glow,
        Ok("wgpu") => eframe::Renderer::Wgpu,
        _ if cfg!(windows) => eframe::Renderer::Glow,
        _ => eframe::Renderer::Wgpu,
    };
    let options = eframe::NativeOptions {
        renderer,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(icon()).with_title("Kindling").with_inner_size(size()).with_min_inner_size([1100.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native("Kindling", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}

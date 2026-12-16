#![cfg_attr(windows, windows_subsystem = "windows")]
#![allow(clippy::chunks_exact_to_as_chunks, clippy::type_complexity)]
//! Kindling: desktop app for the Atomic AmpliFire 6 / 12 (and AF3, original). Unofficial.

mod app;
mod cache;
mod skin;
mod widgets;
mod worker;

/// Window size; KINDLING_SIZE=WxH overrides it (used for screenshots).
fn size() -> [f32; 2] {
    std::env::var("KINDLING_SIZE")
        .ok()
        .and_then(|s| {
            s.split_once('x')
                .and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]))
        })
        .unwrap_or([1440.0, 900.0])
}

/// The window icon, from the same artwork as the .exe and Linux icons.
fn icon() -> eframe::egui::IconData {
    let mut dec = png::Decoder::new(std::io::Cursor::new(include_bytes!(
        "../../../assets/icon/icon-256.png"
    )));
    dec.set_transformations(png::Transformations::EXPAND);
    let mut reader = dec.read_info().expect("icon png");
    let mut rgba = vec![0; reader.output_buffer_size().expect("icon size")];
    let info = reader.next_frame(&mut rgba).expect("icon frame");
    rgba.truncate(info.buffer_size());
    eframe::egui::IconData {
        rgba,
        width: info.width,
        height: info.height,
    }
}

fn run(renderer: eframe::Renderer) -> eframe::Result {
    let options = eframe::NativeOptions {
        renderer,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(icon())
            .with_title("Kindling")
            .with_inner_size(size())
            .with_min_inner_size([1100.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Kindling",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}

/// Starts with wgpu (Direct3D / Metal / Vulkan). If that fails, for example under Wine or
/// without a suitable driver, starts again once with OpenGL. A process can only open its
/// window system once, so the retry is a fresh start of this program.
/// KINDLING_RENDERER=wgpu|glow picks one and disables the retry.
fn main() -> std::process::ExitCode {
    let forced = std::env::var("KINDLING_RENDERER").ok();
    let renderer = match forced.as_deref() {
        Some("glow") => eframe::Renderer::Glow,
        _ => eframe::Renderer::Wgpu,
    };
    let ok = match std::panic::catch_unwind(|| run(renderer)) {
        Ok(Ok(())) => true,
        Ok(Err(e)) => {
            eprintln!("Kindling could not start with {renderer:?}: {e}");
            false
        }
        Err(_) => false,
    };
    if ok {
        return std::process::ExitCode::SUCCESS;
    }
    if forced.is_none()
        && let Ok(exe) = std::env::current_exe()
    {
        eprintln!("Retrying with OpenGL…");
        if let Ok(status) = std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .env("KINDLING_RENDERER", "glow")
            .status()
        {
            return if status.success() {
                std::process::ExitCode::SUCCESS
            } else {
                std::process::ExitCode::FAILURE
            };
        }
    }
    std::process::ExitCode::FAILURE
}

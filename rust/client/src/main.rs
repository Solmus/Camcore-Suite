mod audio;
mod bridge;
mod controller;
mod ffmpeg;
mod net;
mod ui;
mod update;

use gtk4::prelude::*;

fn main() {
    // Renderizador Cairo por padrão: mantém o consumo de RAM do cliente bem
    // baixo (~70 MB em vez de ~240 MB com renderizadores GL/Vulkan via
    // llvmpipe). Pode ser sobrescrito definindo GSK_RENDERER no ambiente.
    if std::env::var_os("GSK_RENDERER").is_none() {
        std::env::set_var("GSK_RENDERER", "cairo");
    }

    let app = gtk4::Application::builder()
        .application_id("com.camcore.client")
        .build();
    app.connect_activate(|app| ui::start(app));
    let _ = app.run();
}

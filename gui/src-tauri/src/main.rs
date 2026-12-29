// no console window next to the app in Windows release builds
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod changes;
mod commands;
mod files;
mod info;
mod library;
mod player;
mod settings;
mod steps;
mod themes;

fn main() {
    let result = tauri::Builder::default()
        .manage(commands::AppState::default())
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::connect,
            commands::list_themes,
            commands::choose_theme,
            commands::show_threads,
            commands::save_theme,
            commands::delete_theme,
            commands::playlists,
            commands::parse_command,
            commands::preview,
            commands::audio_features,
            commands::item_info,
            commands::player,
            commands::player_devices,
            commands::up_next,
            commands::recently_played,
            commands::player_action,
            commands::play_tracks,
            commands::queue_tracks,
            commands::save_playlist,
            commands::add_to_playlist,
            commands::forget_tracks,
            commands::pending_changes,
            commands::push_changes,
            commands::discard_changes,
        ])
        .run(tauri::generate_context!());
    if let Err(e) = result {
        eprintln!("Error: couldn't start spt: {}", e);
        std::process::exit(1);
    }
}

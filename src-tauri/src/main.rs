#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
#[global_allocator]
static ALLOC: ai_usage_tracker_lib::macos_alloc::MacosAlloc = ai_usage_tracker_lib::macos_alloc::MacosAlloc;

fn main() {
  if let Some(code) = ai_usage_tracker_lib::cli_mode() {
    std::process::exit(code);
  }
  ai_usage_tracker_lib::run();
}

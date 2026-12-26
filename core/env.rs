/// The runtime environment the app was built for.
///
/// Pure and Tauri-free: it only models the environment concept. Directory
/// concerns live in the config/db path code, not here.
#[derive(Debug)]
pub enum Env {
    Dev,
    Prod,
}

impl Env {
    /// Resolve the current environment at compile time.
    /// `tauri dev` sets `cfg(dev)`; `tauri build` does not.
    pub fn current() -> Env {
        if cfg!(dev) {
            Env::Dev
        } else {
            Env::Prod
        }
    }

    pub fn is_dev(&self) -> bool {
        matches!(self, Env::Dev)
    }

    /// Env-named subdirectory used to isolate this env's data on disk
    /// (Dev -> "dev", Prod -> "prod").
    pub fn name(&self) -> String {
        format!("{:?}", self).to_lowercase()
    }
}

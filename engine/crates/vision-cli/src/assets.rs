//! Locate the recognizer, its dictionary, ONNX Runtime and the item catalog.
//!
//! Everything has an explicit override. Without one, the same folders the
//! shipped app uses are searched, then the development `spike/models` folder.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use vision_catalog::Catalog;
use vision_store::Profile;

#[derive(Debug, Clone)]
pub struct ModelFiles {
    pub model: PathBuf,
    pub dict: PathBuf,
    pub runtime: PathBuf,
}

impl ModelFiles {
    pub fn describe(&self) -> String {
        format!(
            "{} ({}) · {} ({}) · {} ({})",
            self.model.file_name().unwrap_or_default().to_string_lossy(),
            bytes(&self.model),
            self.dict.file_name().unwrap_or_default().to_string_lossy(),
            bytes(&self.dict),
            self.runtime
                .file_name()
                .unwrap_or_default()
                .to_string_lossy(),
            bytes(&self.runtime)
        )
    }
}

pub fn bytes(path: impl AsRef<Path>) -> String {
    match std::fs::metadata(path) {
        Ok(metadata) => {
            let size = metadata.len() as f64;
            if size >= 1024.0 * 1024.0 {
                format!("{:.1} MB", size / (1024.0 * 1024.0))
            } else {
                format!("{:.0} KB", size / 1024.0)
            }
        }
        Err(_) => "missing".to_owned(),
    }
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
}

/// Candidate model folders, most specific first.
pub fn model_dirs(profile: &Profile) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(raw) = std::env::var_os("BDO_VISION_MODELS_DIR") {
        dirs.push(PathBuf::from(raw));
    }
    dirs.push(profile.root.join("models"));
    if let Some(exe) = exe_dir() {
        dirs.push(exe.join("models"));
        // A development build under engine/target/<profile> can still find
        // the measured spike assets without copying 38 MB per rebuild.
        dirs.push(exe.join("../../../spike/models"));
    }
    dirs.push(PathBuf::from("models"));
    dirs.push(PathBuf::from("spike/models"));
    dirs.push(PathBuf::from("engine/spike/models"));
    // Keep the priority order: a profile's own models must win over a
    // development checkout. Only remove repeated paths.
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|dir| seen.insert(dir.clone()));
    dirs
}

/// Find the model assets. `--models DIR` wins; individual files can still be
/// overridden to test a different export.
pub fn find_models(
    profile: &Profile,
    models_dir: Option<&str>,
    model: Option<&str>,
    dict: Option<&str>,
    runtime: Option<&str>,
) -> Result<ModelFiles> {
    let directories: Vec<PathBuf> = match models_dir {
        Some(dir) => vec![PathBuf::from(dir)],
        None => model_dirs(profile),
    };
    for directory in &directories {
        let model_path = directory.join("paddle_rec.onnx");
        let dict_path = directory.join("dict.txt");
        if model_path.is_file() && dict_path.is_file() {
            let runtime_path = directory.join("onnxruntime.dll");
            let absolute = |path: PathBuf| path.canonicalize().unwrap_or(path);
            return Ok(ModelFiles {
                model: absolute(model.map(PathBuf::from).unwrap_or(model_path)),
                dict: absolute(dict.map(PathBuf::from).unwrap_or(dict_path)),
                runtime: absolute(
                    runtime
                        .map(PathBuf::from)
                        .or_else(|| runtime_path.is_file().then_some(runtime_path))
                        .or_else(|| std::env::var_os("ORT_DYLIB_PATH").map(PathBuf::from))
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "onnxruntime.dll is missing beside the model; pass --runtime or set ORT_DYLIB_PATH"
                            )
                        })?,
                ),
            });
        }
    }
    bail!(
        "recognizer assets not found; put paddle_rec.onnx, dict.txt and onnxruntime.dll in {} or pass --models DIR",
        profile.root.join("models").display()
    )
}

/// Read a catalog file: a generated `item-catalog.sqlite3` or a JSON name list.
pub fn load_catalog_file(path: &Path) -> Result<Catalog> {
    let names: Vec<String> = match path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("sqlite3" | "db") => vision_store::catalog_names(path)
            .with_context(|| format!("read catalog {}", path.display()))?,
        _ => {
            let data: Vec<serde_json::Value> = serde_json::from_str(
                &std::fs::read_to_string(path)
                    .with_context(|| format!("read catalog {}", path.display()))?,
            )
            .with_context(|| format!("parse catalog {}", path.display()))?;
            data.into_iter()
                .filter_map(|value| match value {
                    serde_json::Value::String(name) => Some(name),
                    serde_json::Value::Object(object) => {
                        object.get("name")?.as_str().map(str::to_owned)
                    }
                    _ => None,
                })
                .filter(|name| !name.trim().is_empty())
                .collect()
        }
    };
    Ok(Catalog::from_names(names))
}

#[derive(Debug)]
pub struct LoadedCatalog {
    pub catalog: Catalog,
    pub source: String,
}

/// The profile's generated catalog, else the bundled public names.
pub fn load_catalog(profile: &Profile, explicit: Option<&str>) -> Result<LoadedCatalog> {
    if let Some(path) = explicit {
        let catalog = load_catalog_file(Path::new(path))?;
        if catalog.is_empty() {
            bail!("the item catalog at {path} is empty");
        }
        return Ok(LoadedCatalog {
            catalog,
            source: path.to_owned(),
        });
    }
    let generated = profile.catalog();
    if generated.is_file() {
        let catalog = load_catalog_file(&generated)?;
        if !catalog.is_empty() {
            return Ok(LoadedCatalog {
                catalog,
                source: format!("{} (generated)", generated.display()),
            });
        }
    }
    let catalog = Catalog::bundled();
    if catalog.is_empty() {
        bail!("no item names are available; generate the profile's item catalog");
    }
    let count = catalog.len();
    Ok(LoadedCatalog {
        catalog,
        source: format!("{count} public names bundled with this build"),
    })
}

pub fn environment(files: &ModelFiles) -> Result<ort::environment::Environment> {
    environment_from(Some(&files.runtime))
}

/// Runtime knobs that change cost without changing recognition.
///
/// `Default` is the shipped configuration. `vision bench` can override both so
/// the arena and thread trade-off stays measurable instead of folklore.
#[derive(Debug, Clone, Copy)]
pub struct SessionTuning {
    /// Keep ONNX Runtime's per-inference CPU arena. It reserves memory up front
    /// to avoid allocations inside a run.
    pub cpu_arena: bool,
}

impl Default for SessionTuning {
    fn default() -> Self {
        Self { cpu_arena: true }
    }
}

/// Load the recognizer with the settings the engine ships.
///
/// The default memory pattern stays enabled: disabling it measured ~15 % slower
/// on the same fixtures and did not lower peak private memory, so the faster
/// default is the honest choice. `vision bench` keeps this measurable.
pub fn session(
    environment: &ort::environment::Environment,
    model: &Path,
) -> Result<ort::session::Session> {
    session_with(environment, model, SessionTuning::default())
}

pub fn session_with(
    environment: &ort::environment::Environment,
    model: &Path,
    tuning: SessionTuning,
) -> Result<ort::session::Session> {
    let cpu = ort::ep::CPU::default()
        .with_arena_allocator(tuning.cpu_arena)
        .build();
    let mut builder = ort::session::Session::builder(environment)
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .with_optimization_level(ort::session::builder::GraphOptimizationLevel::All)
        .map_err(|error| anyhow::anyhow!("configure graph optimization: {error}"))?
        .with_execution_providers([cpu])
        .map_err(|error| anyhow::anyhow!("configure CPU provider: {error}"))?;
    builder
        .commit_from_file(model)
        .with_context(|| format!("load model {}", model.display()))
}

/// Load ONNX Runtime from an explicit DLL, `ORT_DYLIB_PATH`, or the measured
/// development locations. Never a system-wide guess: the version is part of the
/// product's supply chain.
pub fn environment_from(runtime: Option<&Path>) -> Result<ort::environment::Environment> {
    if let Some(path) = runtime {
        return Ok(ort::init_from(path)
            .with_context(|| format!("load ONNX Runtime {}", path.display()))?
            .with_name("bdo-vision")
            .build()?);
    }
    if let Some(path) = std::env::var_os("ORT_DYLIB_PATH") {
        return Ok(ort::init_from(path)
            .with_context(|| "load ONNX Runtime from ORT_DYLIB_PATH")?
            .with_name("bdo-vision")
            .build()?);
    }
    for candidate in ["models/onnxruntime.dll", "spike/models/onnxruntime.dll"] {
        if Path::new(candidate).is_file() {
            return Ok(ort::init_from(candidate)
                .with_context(|| format!("load ONNX Runtime {candidate}"))?
                .with_name("bdo-vision")
                .build()?);
        }
    }
    bail!("ONNX Runtime not found; pass --runtime or set ORT_DYLIB_PATH")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn catalog_files_can_be_json_objects_or_strings() {
        let folder = tempdir().unwrap();
        let path = folder.path().join("names.json");
        std::fs::write(&path, r#"["Black Stone",{"name":"Cron Stone"},""]"#).unwrap();
        let catalog = load_catalog_file(&path).unwrap();
        assert_eq!(catalog.len(), 2);
    }

    #[test]
    fn profile_models_keep_priority_over_a_checkout() {
        let folder = tempdir().unwrap();
        let profile = Profile::at(folder.path().join("profile"));
        let dirs = model_dirs(&profile);
        let profile_at = dirs
            .iter()
            .position(|dir| *dir == profile.root.join("models"))
            .expect("profile models are searched");
        let spike_at = dirs
            .iter()
            .position(|dir| dir.ends_with("spike/models"))
            .expect("the development checkout is a fallback");
        assert!(profile_at < spike_at, "priority order was sorted away");
    }

    #[test]
    fn a_missing_models_folder_has_a_clear_error() {
        let folder = tempdir().unwrap();
        let profile = Profile::at(folder.path());
        let error = find_models(
            &profile,
            Some(&folder.path().join("nope").to_string_lossy()),
            None,
            None,
            None,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("paddle_rec.onnx"), "{error}");
    }
}

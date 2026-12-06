//! Хранение проектов, миграции формата и совместимый экспорт.

use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

use crate::{
    fem::FemProject, Diagram, EffectsSelection, Node, Rigidity, StructuralModel, ThermalExpansion,
};
use serde::{Deserialize, Serialize};

use crate::view_state::CanvasViewState;

pub const CURRENT_SCHEMA_VERSION: u32 = 11;
const PROJECT_FORMAT_ID: &str = "mohr-frame-project";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectData {
    pub model: StructuralModel,
    #[serde(default)]
    pub fem: FemProject,
    pub rigidity: Rigidity,
    #[serde(default)]
    pub thermal_expansion: ThermalExpansion,
    #[serde(default)]
    pub effects: EffectsSelection,
    pub show_values: bool,
    #[serde(default)]
    pub view_state: CanvasViewState,
    #[serde(default)]
    pub calculation_rounding: bool,
    #[serde(default = "default_calculation_decimals")]
    pub calculation_decimals: u8,
}

fn default_calculation_decimals() -> u8 {
    2
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProjectFileV2 {
    format: String,
    schema_version: u32,
    created_with: String,
    minimum_reader: String,
    data: ProjectData,
}

#[derive(Debug, Clone, Deserialize)]
struct LegacyProjectV1 {
    format_version: u32,
    model: StructuralModel,
    rigidity: Rigidity,
    show_values: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct ProjectProbe {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    format_version: u32,
}

#[derive(Debug, Clone)]
pub struct LoadedProject {
    pub data: ProjectData,
    pub path: PathBuf,
    pub migrated_from_legacy: bool,
    pub geometry_warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectPaths {
    pub directory: PathBuf,
    pub scheme: PathBuf,
    pub report: PathBuf,
    pub legacy_export: PathBuf,
    pub backup: PathBuf,
}

pub fn save_project(project_name: &str, data: &ProjectData) -> Result<PathBuf, String> {
    let paths = project_paths(project_name)?;
    save_project_with_paths(&paths, data)
}

/// Сохраняет проект обратно в файл, выбранный пользователем. Родительская
/// папка выбранного `*.mohr.ron` считается папкой проекта.
pub fn save_project_to_path(path: &Path, data: &ProjectData) -> Result<PathBuf, String> {
    let paths = project_paths_from_scheme(path)?;
    save_project_with_paths(&paths, data)
}

fn save_project_with_paths(paths: &ProjectPaths, data: &ProjectData) -> Result<PathBuf, String> {
    data.model.validate()?;
    fs::create_dir_all(&paths.directory).map_err(|error| {
        format!(
            "не удалось создать папку проекта {}: {error}",
            paths.directory.display()
        )
    })?;

    let file = ProjectFileV2 {
        format: PROJECT_FORMAT_ID.into(),
        schema_version: CURRENT_SCHEMA_VERSION,
        created_with: env!("CARGO_PKG_VERSION").into(),
        minimum_reader: "0.9.5".into(),
        data: data.clone(),
    };
    let text = ron::ser::to_string_pretty(&file, ron::ser::PrettyConfig::default())
        .map_err(|error| format!("не удалось подготовить файл: {error}"))?;

    if paths.scheme.is_file() {
        if let Some(parent) = paths.backup.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("не удалось создать папку резервных копий: {error}"))?;
        }
        fs::copy(&paths.scheme, &paths.backup).map_err(|error| {
            format!(
                "не удалось создать резервную копию {}: {error}",
                paths.backup.display()
            )
        })?;
    }
    atomic_write(&paths.scheme, text.as_bytes())?;
    Ok(paths.scheme.clone())
}

/// Открывает непосредственно выбранный файл проекта независимо от того,
/// где он находится на диске.
pub fn load_project_from_path(path: &Path) -> Result<LoadedProject, String> {
    project_paths_from_scheme(path)?;
    let text = fs::read_to_string(path)
        .map_err(|error| format!("не удалось открыть {}: {error}", path.display()))?;
    let (data, migrated_from_legacy) = deserialize_project_text(&text)?;
    let geometry_warning = data.model.validate().err();
    Ok(LoadedProject {
        data,
        path: path.to_path_buf(),
        migrated_from_legacy,
        geometry_warning,
    })
}

pub fn save_word_report(project_name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let paths = project_paths(project_name)?;
    save_word_report_with_paths(&paths, bytes)
}

pub fn save_word_report_for_path(path: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let paths = project_paths_from_scheme(path)?;
    save_word_report_with_paths(&paths, bytes)
}

pub fn save_fem_word_report(project_name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let paths = project_paths(project_name)?;
    save_fem_word_report_with_paths(&paths, bytes)
}

pub fn save_fem_word_report_for_path(path: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let paths = project_paths_from_scheme(path)?;
    save_fem_word_report_with_paths(&paths, bytes)
}

fn save_fem_word_report_with_paths(paths: &ProjectPaths, bytes: &[u8]) -> Result<PathBuf, String> {
    fs::create_dir_all(&paths.directory).map_err(|error| {
        format!(
            "не удалось создать папку проекта {}: {error}",
            paths.directory.display()
        )
    })?;
    let name = project_name_from_path(&paths.scheme)?;
    let destination = paths.directory.join(format!("{name}-fem-report.docx"));
    atomic_write(&destination, bytes)?;
    Ok(destination)
}

fn save_word_report_with_paths(paths: &ProjectPaths, bytes: &[u8]) -> Result<PathBuf, String> {
    fs::create_dir_all(&paths.directory).map_err(|error| {
        format!(
            "не удалось создать папку проекта {}: {error}",
            paths.directory.display()
        )
    })?;
    atomic_write(&paths.report, bytes)?;
    Ok(paths.report.clone())
}

/// Явный экспорт в старый формат. Поворот и состояние камеры
/// сознательно опускаются, чтобы v0.5.0 гарантированно прочитала файл.
pub fn export_for_v050(project_name: &str, data: &ProjectData) -> Result<PathBuf, String> {
    let paths = project_paths(project_name)?;
    export_for_v050_with_paths(&paths, data)
}

pub fn export_for_v050_for_path(path: &Path, data: &ProjectData) -> Result<PathBuf, String> {
    let paths = project_paths_from_scheme(path)?;
    export_for_v050_with_paths(&paths, data)
}

fn export_for_v050_with_paths(paths: &ProjectPaths, data: &ProjectData) -> Result<PathBuf, String> {
    data.model.validate()?;
    if data
        .model
        .rods
        .iter()
        .any(|rod| rod.release_start_moment || rod.release_end_moment || rod.is_tie)
    {
        return Err(
            "экспорт v0.5.0 не поддерживает внутренние шарниры и затяжки; сохраните проект в текущем формате"
                .into(),
        );
    }
    let values = data
        .model
        .rods
        .iter()
        .map(|rod| data.model.rigidity_value(rod, data.rigidity))
        .collect::<Result<Vec<_>, _>>()?;
    let all_numeric = values.iter().all(|value| value.numeric);
    let all_analytic = values.iter().all(|value| !value.numeric);
    if !all_numeric && !all_analytic {
        return Err("экспорт v0.5.0 не поддерживает смесь числовых и аналитических EI".into());
    }
    let legacy_rigidity = if all_numeric {
        Rigidity::numeric(1.0)?
    } else {
        Rigidity::Symbolic
    };
    fs::create_dir_all(&paths.directory).map_err(|error| {
        format!(
            "не удалось создать папку проекта {}: {error}",
            paths.directory.display()
        )
    })?;
    let legacy = LegacyProjectExport {
        format_version: 1,
        model: LegacyModelExport {
            nodes: &data.model.nodes,
            rods: data
                .model
                .rods
                .iter()
                .zip(&values)
                .map(|(rod, value)| {
                    let mut legacy = LegacyRodExport::from(rod);
                    legacy.rigidity_factor = if value.numeric {
                        value.numeric_value().unwrap_or(1.0)
                    } else {
                        value.symbolic_factor
                    };
                    legacy
                })
                .collect(),
            target_node: data.model.target_node,
        },
        rigidity: legacy_rigidity,
        show_values: data.show_values,
    };
    let text = ron::ser::to_string_pretty(&legacy, ron::ser::PrettyConfig::default())
        .map_err(|error| format!("не удалось подготовить совместимую копию: {error}"))?;
    atomic_write(&paths.legacy_export, text.as_bytes())?;
    Ok(paths.legacy_export.clone())
}

pub(crate) fn deserialize_project_text(text: &str) -> Result<(ProjectData, bool), String> {
    let probe: ProjectProbe =
        ron::from_str(text).map_err(|error| format!("файл проекта повреждён: {error}"))?;
    if probe.schema_version != 0 {
        let schema_version = probe.schema_version;
        if schema_version > CURRENT_SCHEMA_VERSION {
            return Err(format!(
                "файл создан более новой версией программы (schema {schema_version}); обновите Mohr Frame"
            ));
        }
        if schema_version < 2 {
            return Err(format!("версия схемы {schema_version} не поддерживается"));
        }
        let file: ProjectFileV2 =
            ron::from_str(text).map_err(|error| format!("файл проекта повреждён: {error}"))?;
        if file.format != PROJECT_FORMAT_ID {
            return Err(format!("неизвестный формат проекта: {}", file.format));
        }
        file.data.model.validate_for_loading()?;
        let mut data = file.data;
        if schema_version < 5 {
            data.model
                .ensure_property_presets(data.rigidity, data.thermal_expansion);
        }
        if schema_version < 9 {
            data.model.local_axis_mode = crate::LocalAxisMode::EndpointOrder;
        }
        return Ok((data, schema_version < CURRENT_SCHEMA_VERSION));
    }

    if probe.format_version == 1 {
        let legacy: LegacyProjectV1 =
            ron::from_str(text).map_err(|error| format!("файл v0.5.0 повреждён: {error}"))?;
        if legacy.format_version != 1 {
            return Err("неподдерживаемая версия файла".into());
        }
        legacy.model.validate_for_loading()?;
        let mut data = ProjectData {
            model: legacy.model,
            fem: FemProject::default(),
            rigidity: legacy.rigidity,
            thermal_expansion: ThermalExpansion::Symbolic,
            effects: EffectsSelection::default(),
            show_values: legacy.show_values,
            view_state: CanvasViewState::default(),
            calculation_rounding: false,
            calculation_decimals: 2,
        };
        data.model
            .ensure_property_presets(data.rigidity, data.thermal_expansion);
        data.model.local_axis_mode = crate::LocalAxisMode::EndpointOrder;
        return Ok((data, true));
    }

    Err("не удалось определить версию файла проекта".into())
}

#[derive(Serialize)]
struct LegacyProjectExport<'a> {
    format_version: u32,
    model: LegacyModelExport<'a>,
    rigidity: Rigidity,
    show_values: bool,
}

#[derive(Serialize)]
struct LegacyModelExport<'a> {
    nodes: &'a [Node],
    rods: Vec<LegacyRodExport<'a>>,
    target_node: usize,
}

#[derive(Serialize)]
struct LegacyRodExport<'a> {
    id: &'a str,
    start_node: usize,
    end_node: usize,
    rigidity_factor: f64,
    normal_diagram: &'a Diagram,
    shear_diagram: &'a Diagram,
    load_diagram: &'a Diagram,
    unit_x_diagram: &'a Diagram,
    unit_y_diagram: &'a Diagram,
}

impl<'a> From<&'a crate::Rod> for LegacyRodExport<'a> {
    fn from(rod: &'a crate::Rod) -> Self {
        Self {
            id: &rod.id,
            start_node: rod.start_node,
            end_node: rod.end_node,
            rigidity_factor: rod.rigidity_factor,
            normal_diagram: &rod.normal_diagram,
            shear_diagram: &rod.shear_diagram,
            load_diagram: &rod.load_diagram,
            unit_x_diagram: &rod.unit_x_diagram,
            unit_y_diagram: &rod.unit_y_diagram,
        }
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "некорректное имя файла".to_string())?;
    let temporary = path.with_file_name(format!(".{file_name}.tmp"));
    let mut file = File::create(&temporary)
        .map_err(|error| format!("не удалось создать {}: {error}", temporary.display()))?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|error| format!("не удалось записать {}: {error}", temporary.display()))?;

    #[cfg(windows)]
    if path.exists() {
        fs::remove_file(path)
            .map_err(|error| format!("не удалось заменить {}: {error}", path.display()))?;
    }
    fs::rename(&temporary, path)
        .map_err(|error| format!("не удалось сохранить {}: {error}", path.display()))
}

pub fn sanitize_project_name_input(value: &str) -> String {
    let trimmed = value.trim();
    let lowercase = trimmed.to_ascii_lowercase();
    let name = if lowercase.ends_with(".mohr.ron") {
        &trimmed[..trimmed.len() - ".mohr.ron".len()]
    } else if lowercase.ends_with(".ron") {
        &trimmed[..trimmed.len() - ".ron".len()]
    } else {
        trimmed
    };
    name.chars()
        .filter(|character| character.is_alphanumeric() || matches!(character, ' ' | '_' | '-'))
        .take(64)
        .collect()
}

fn validated_project_name(value: &str) -> Result<&str, String> {
    let name = value.trim();
    if name.is_empty() {
        return Err("задайте имя проекта".into());
    }
    if name.len() > 128
        || !name
            .chars()
            .all(|character| character.is_alphanumeric() || matches!(character, ' ' | '_' | '-'))
    {
        return Err(
            "имя проекта может содержать только буквы, цифры, пробел, дефис и подчёркивание".into(),
        );
    }
    let uppercase = name.to_ascii_uppercase();
    let reserved = matches!(uppercase.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| {
            uppercase.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
            })
        });
    if reserved {
        return Err("это имя зарезервировано Windows; выберите другое".into());
    }
    Ok(name)
}

pub fn project_paths(project_name: &str) -> Result<ProjectPaths, String> {
    let name = validated_project_name(project_name)?;
    let directory = project_root_dir().join(name);
    Ok(ProjectPaths {
        scheme: directory.join(format!("{name}.mohr.ron")),
        report: directory.join(format!("{name}-report.docx")),
        legacy_export: directory.join(format!("{name}-for-v0.5.0.mohr.ron")),
        backup: directory
            .join("backups")
            .join(format!("{name}-previous.mohr.ron")),
        directory,
    })
}

/// Формирует все пути проекта относительно папки выбранного файла схемы.
/// В отличие от нового проекта дополнительная вложенная папка не создаётся:
/// папкой проекта считается уже существующий родитель `*.mohr.ron`.
pub fn project_paths_from_scheme(path: &Path) -> Result<ProjectPaths, String> {
    let name = project_name_from_path(path)?;
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    Ok(ProjectPaths {
        scheme: path.to_path_buf(),
        report: directory.join(format!("{name}-report.docx")),
        legacy_export: directory.join(format!("{name}-for-v0.5.0.mohr.ron")),
        backup: directory
            .join("backups")
            .join(format!("{name}-previous.mohr.ron")),
        directory,
    })
}

pub fn project_name_from_path(path: &Path) -> Result<String, String> {
    let file_name = path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| "некорректное имя файла проекта".to_string())?;
    let suffix = ".mohr.ron";
    if !file_name.to_ascii_lowercase().ends_with(suffix) {
        return Err("выберите файл проекта с расширением .mohr.ron".into());
    }
    let name = &file_name[..file_name.len() - suffix.len()];
    if name.trim().is_empty() {
        return Err("имя файла проекта не может быть пустым".into());
    }
    Ok(name.to_string())
}

pub fn project_root_dir() -> PathBuf {
    if let Ok(current) = std::env::current_dir() {
        if current.join("Cargo.toml").is_file() {
            return current;
        }
    }
    let Some(executable_dir) = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
    else {
        return PathBuf::from(".");
    };
    if executable_dir.ends_with(Path::new("Contents/MacOS")) {
        let fallback = executable_dir.clone();
        return executable_dir
            .parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
            .map_or(fallback, Path::to_path_buf);
    }
    executable_dir
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Diagram, Node, Point, SupportDirection, SupportMotion};

    fn sample_data() -> ProjectData {
        ProjectData {
            model: StructuralModel {
                nodes: vec![
                    Node {
                        id: "A".into(),
                        position: Point { x: 0.0, y: 0.0 },
                    },
                    Node {
                        id: "B".into(),
                        position: Point { x: 1.0, y: 0.0 },
                    },
                ],
                rods: vec![crate::Rod {
                    id: "AB".into(),
                    start_node: 0,
                    end_node: 1,
                    is_tie: false,
                    local_axis_inverted: false,
                    release_start_moment: false,
                    release_end_moment: false,
                    rigidity_preset_id: None,
                    thermal_preset_id: None,
                    rigidity_factor: 1.0,
                    section_height: 0.5,
                    thermal_expansion_factor: 1.0,
                    temperature: None,
                    normal_diagram: Diagram::default(),
                    shear_diagram: Diagram::default(),
                    load_diagram: Diagram::default(),
                    unit_x_diagram: Diagram::default(),
                    unit_y_diagram: Diagram::default(),
                    unit_rotation_diagram: Diagram::default(),
                    unit_normal_x_diagram: Diagram::default(),
                    unit_normal_y_diagram: Diagram::default(),
                    unit_normal_rotation_diagram: Diagram::default(),
                }],
                target_node: 1,
                local_axis_mode: crate::LocalAxisMode::EndpointOrder,
                rigidity_presets: Vec::new(),
                thermal_presets: Vec::new(),
                supports: Vec::new(),
            },
            fem: FemProject::default(),
            rigidity: Rigidity::Symbolic,
            thermal_expansion: ThermalExpansion::Symbolic,
            effects: EffectsSelection::default(),
            show_values: true,
            view_state: CanvasViewState::default(),
            calculation_rounding: false,
            calculation_decimals: 2,
        }
    }

    #[test]
    fn project_uses_dedicated_folder_and_fixed_extension() {
        let paths = project_paths("first_scheme").unwrap();
        assert_eq!(paths.directory.file_name().unwrap(), "first_scheme");
        assert_eq!(paths.scheme.file_name().unwrap(), "first_scheme.mohr.ron");
        assert_eq!(
            paths.report.file_name().unwrap(),
            "first_scheme-report.docx"
        );
        assert!(project_paths("first_scheme.mohr.ron").is_err());
        assert!(project_paths("../first_scheme").is_err());
        assert!(project_paths("CON").is_err());
        assert!(project_paths("").is_err());
    }

    #[test]
    fn selected_scheme_parent_is_treated_as_project_directory() {
        let scheme = PathBuf::from("transferred_project").join("first_scheme.mohr.ron");
        let paths = project_paths_from_scheme(&scheme).unwrap();
        assert_eq!(paths.directory, PathBuf::from("transferred_project"));
        assert_eq!(paths.scheme, scheme);
        assert_eq!(
            paths.report,
            PathBuf::from("transferred_project").join("first_scheme-report.docx")
        );
        assert_eq!(
            project_name_from_path(&paths.scheme).unwrap(),
            "first_scheme"
        );
        assert!(project_paths_from_scheme(Path::new("first_scheme.ron")).is_err());
    }

    #[test]
    fn legacy_filename_is_migrated_to_name_only() {
        assert_eq!(sanitize_project_name_input("scheme.mohr.ron"), "scheme");
        assert_eq!(sanitize_project_name_input("Моя схема.ron"), "Моя схема");
        assert_eq!(sanitize_project_name_input("bad/name?.ron"), "badname");
    }

    #[test]
    fn current_format_roundtrip_preserves_view_state() {
        let mut data = sample_data();
        data.calculation_rounding = true;
        data.calculation_decimals = 3;
        data.model.rigidity_presets.push(crate::PropertyPreset {
            id: 7,
            name: "Балка 2".into(),
            value: crate::PropertyValue {
                numeric: true,
                mantissa: 2.0,
                exponent: 5,
                ..crate::PropertyValue::default()
            },
        });
        data.model.thermal_presets.push(crate::PropertyPreset {
            id: 8,
            name: "Сталь".into(),
            value: crate::PropertyValue {
                symbolic_factor: 3.0,
                ..crate::PropertyValue::default()
            },
        });
        data.model.rods[0].rigidity_preset_id = Some(7);
        data.model.rods[0].thermal_preset_id = Some(8);
        data.model.rods[0].local_axis_inverted = true;
        data.model.local_axis_mode = crate::LocalAxisMode::RightOrUp;
        data.view_state.camera.zoom = 2.5;
        data.view_state.ordinate_scales[3] = 1.75;
        data.model.supports.push(SupportMotion {
            node: 0,
            direction: SupportDirection::Vertical,
            normal_deg: 90.0,
            displacement: 0.25,
            unit_x_reaction: 2.0,
            unit_y_reaction: -1.0,
            unit_rotation_reaction: 0.5,
        });
        data.fem.reconcile(&data.model);
        data.fem.nodes[0].support = crate::fem::SupportKind::Fixed;
        data.fem.members[0].ea = 2.0e5;
        data.fem.members[0].ei = 3.0e3;
        data.fem.members[0].qy = -5.0;
        data.fem.units.rotation = false;
        let file = ProjectFileV2 {
            format: PROJECT_FORMAT_ID.into(),
            schema_version: CURRENT_SCHEMA_VERSION,
            created_with: "test".into(),
            minimum_reader: "0.5.1".into(),
            data: data.clone(),
        };
        let text = ron::ser::to_string(&file).unwrap();
        let (restored, migrated) = deserialize_project_text(&text).unwrap();
        assert!(!migrated);
        assert_eq!(restored, data);
    }

    #[test]
    fn current_format_preserves_ideal_tie_type() {
        let mut data = sample_data();
        data.model.rods[0].is_tie = true;
        let file = ProjectFileV2 {
            format: PROJECT_FORMAT_ID.into(),
            schema_version: CURRENT_SCHEMA_VERSION,
            created_with: "test".into(),
            minimum_reader: "0.9.5".into(),
            data,
        };
        let text = ron::ser::to_string(&file).unwrap();
        let (restored, migrated) = deserialize_project_text(&text).unwrap();
        assert!(!migrated);
        assert!(restored.model.rods[0].is_tie);
    }

    #[test]
    fn previous_schema_without_tie_field_loads_as_frame_member() {
        let file = ProjectFileV2 {
            format: PROJECT_FORMAT_ID.into(),
            schema_version: 10,
            created_with: "0.9.4".into(),
            minimum_reader: "0.9.3".into(),
            data: sample_data(),
        };
        let text = ron::ser::to_string(&file)
            .unwrap()
            .replace("is_tie:false,", "");
        let (restored, migrated) = deserialize_project_text(&text).unwrap();
        assert!(migrated);
        assert!(!restored.model.rods[0].is_tie);
    }

    #[test]
    fn v081_file_without_rounding_settings_uses_full_precision() {
        let file = ProjectFileV2 {
            format: PROJECT_FORMAT_ID.into(),
            schema_version: 7,
            created_with: "0.8.1".into(),
            minimum_reader: "0.8.1".into(),
            data: sample_data(),
        };
        let text = ron::ser::to_string(&file)
            .unwrap()
            .replace("calculation_rounding:false,", "")
            .replace("calculation_decimals:2", "");
        assert!(!text.contains("calculation_rounding"));
        assert!(!text.contains("calculation_decimals"));
        let (loaded, migrated) = deserialize_project_text(&text).unwrap();
        assert!(migrated);
        assert!(!loaded.calculation_rounding);
        assert_eq!(loaded.calculation_decimals, 2);
    }

    #[test]
    fn v092_file_without_axis_mode_keeps_the_previous_right_or_up_rule() {
        let file = ProjectFileV2 {
            format: PROJECT_FORMAT_ID.into(),
            schema_version: 9,
            created_with: "0.9.2".into(),
            minimum_reader: "0.9.2".into(),
            data: sample_data(),
        };
        let text = ron::ser::to_string(&file)
            .unwrap()
            .replace("local_axis_mode:EndpointOrder,", "");
        assert!(!text.contains("local_axis_mode"));
        let (loaded, migrated) = deserialize_project_text(&text).unwrap();
        assert!(migrated);
        assert_eq!(
            loaded.model.local_axis_mode,
            crate::LocalAxisMode::RightOrUp
        );
    }

    #[test]
    fn v080_project_without_hinge_fields_opens_as_rigid_joints() {
        let file = ProjectFileV2 {
            format: PROJECT_FORMAT_ID.into(),
            schema_version: 6,
            created_with: "0.8.0".into(),
            minimum_reader: "0.8.0".into(),
            data: sample_data(),
        };
        let text = ron::ser::to_string(&file).unwrap();
        assert!(text.contains("release_start_moment:false"));
        let text = text
            .replace("release_start_moment:false,", "")
            .replace("release_end_moment:false,", "")
            .replace("local_axis_inverted:false,", "");
        let (loaded, migrated) = deserialize_project_text(&text).unwrap();
        assert!(migrated);
        assert!(!loaded.model.rods[0].release_start_moment);
        assert!(!loaded.model.rods[0].release_end_moment);
        assert!(!loaded.model.rods[0].local_axis_inverted);
        assert_eq!(
            loaded.model.local_axis_mode,
            crate::LocalAxisMode::EndpointOrder
        );
    }

    #[test]
    fn v072_file_without_fem_data_opens_with_empty_calculator() {
        #[derive(Serialize)]
        struct DataV5<'a> {
            model: &'a StructuralModel,
            rigidity: &'a Rigidity,
            thermal_expansion: &'a ThermalExpansion,
            effects: &'a EffectsSelection,
            show_values: bool,
            view_state: &'a CanvasViewState,
        }
        #[derive(Serialize)]
        struct FileV5<'a> {
            format: &'a str,
            schema_version: u32,
            created_with: &'a str,
            minimum_reader: &'a str,
            data: DataV5<'a>,
        }
        let old = sample_data();
        let file = FileV5 {
            format: PROJECT_FORMAT_ID,
            schema_version: 5,
            created_with: "0.7.2",
            minimum_reader: "0.7.1",
            data: DataV5 {
                model: &old.model,
                rigidity: &old.rigidity,
                thermal_expansion: &old.thermal_expansion,
                effects: &old.effects,
                show_values: old.show_values,
                view_state: &old.view_state,
            },
        };
        let text = ron::ser::to_string(&file).unwrap();
        let (loaded, migrated) = deserialize_project_text(&text).unwrap();
        assert!(migrated);
        assert_eq!(loaded.model, old.model);
        assert_eq!(loaded.fem, FemProject::default());
    }

    #[test]
    fn v050_file_is_migrated_with_default_view_and_rotation() {
        let (restored, migrated) =
            deserialize_project_text(include_str!("../examples/example-frame.mohr.ron")).unwrap();
        assert!(migrated);
        assert_eq!(restored.view_state, CanvasViewState::default());
        assert!(restored
            .model
            .rods
            .iter()
            .all(|rod| rod.unit_rotation_diagram == Diagram::default()));
        assert!(restored.model.rods.iter().all(|rod| {
            rod.section_height == 0.5
                && rod.thermal_expansion_factor == 1.0
                && rod.temperature.is_none()
                && rod.unit_normal_x_diagram == Diagram::default()
                && rod.unit_normal_y_diagram == Diagram::default()
                && rod.unit_normal_rotation_diagram == Diagram::default()
        }));
        assert_eq!(restored.thermal_expansion, ThermalExpansion::Symbolic);
        assert_eq!(restored.effects, EffectsSelection::default());
        assert!(restored.model.supports.is_empty());
        assert!(restored
            .model
            .rods
            .iter()
            .all(|rod| rod.rigidity_preset_id.is_some() && rod.thermal_preset_id.is_some()));
    }

    #[test]
    fn v062_schema_is_accepted_and_marked_for_migration() {
        let file = ProjectFileV2 {
            format: PROJECT_FORMAT_ID.into(),
            schema_version: 3,
            created_with: "0.6.2".into(),
            minimum_reader: "0.6.2".into(),
            data: sample_data(),
        };
        // В файле 0.6.2 поле supports отсутствовало.
        let text = ron::ser::to_string(&file).unwrap();
        assert!(text.contains(",supports:[]"));
        let text = text.replace(",supports:[]", "");
        let (restored, migrated) = deserialize_project_text(&text).unwrap();
        assert!(migrated);
        assert!(restored.model.supports.is_empty());
    }

    #[test]
    fn v070_rigidity_and_expansion_are_preserved_as_independent_presets() {
        let mut data = sample_data();
        data.model.rods[0].rigidity_factor = 3.0;
        data.model.rods[0].thermal_expansion_factor = 2.0;
        let file = ProjectFileV2 {
            format: PROJECT_FORMAT_ID.into(),
            schema_version: 4,
            created_with: "0.7.0".into(),
            minimum_reader: "0.7.0".into(),
            data,
        };
        let text = ron::ser::to_string(&file).unwrap();
        let (restored, migrated) = deserialize_project_text(&text).unwrap();
        assert!(migrated);
        let rod = &restored.model.rods[0];
        assert_eq!(
            restored
                .model
                .rigidity_value(rod, restored.rigidity)
                .unwrap()
                .symbolic_factor,
            3.0
        );
        assert_eq!(
            restored
                .model
                .thermal_value(rod, restored.thermal_expansion)
                .unwrap()
                .symbolic_factor,
            2.0
        );
    }

    #[test]
    fn older_project_with_overlapping_points_opens_for_repair() {
        let mut data = sample_data();
        data.model.nodes.push(Node {
            id: "C".into(),
            position: Point { x: 0.0, y: 0.0 },
        });
        let file = ProjectFileV2 {
            format: PROJECT_FORMAT_ID.into(),
            schema_version: 3,
            created_with: "0.6.2".into(),
            minimum_reader: "0.6.2".into(),
            data,
        };
        let text = ron::ser::to_string(&file).unwrap();
        let (restored, migrated) = deserialize_project_text(&text).unwrap();
        assert!(migrated);
        assert!(restored
            .model
            .validate()
            .unwrap_err()
            .contains("одинаковые координаты"));
    }

    #[test]
    fn v051_schema_is_accepted_and_marked_for_migration() {
        let file = ProjectFileV2 {
            format: PROJECT_FORMAT_ID.into(),
            schema_version: 2,
            created_with: "0.5.1".into(),
            minimum_reader: "0.5.1".into(),
            data: sample_data(),
        };
        let text = ron::ser::to_string(&file).unwrap();
        let (_, migrated) = deserialize_project_text(&text).unwrap();
        assert!(migrated);
    }

    #[test]
    fn future_schema_is_rejected_with_clear_message() {
        let text = "(schema_version: 99, format: \"mohr-frame-project\")";
        let error = deserialize_project_text(text).unwrap_err();
        assert!(error.contains("более новой версией"));
    }

    #[test]
    fn legacy_export_omits_new_rotation_and_view_fields() {
        let data = sample_data();
        let legacy = LegacyProjectExport {
            format_version: 1,
            model: LegacyModelExport {
                nodes: &data.model.nodes,
                rods: data.model.rods.iter().map(LegacyRodExport::from).collect(),
                target_node: data.model.target_node,
            },
            rigidity: data.rigidity,
            show_values: data.show_values,
        };
        let text = ron::ser::to_string(&legacy).unwrap();
        assert!(!text.contains("unit_rotation_diagram"));
        assert!(!text.contains("view_state"));
        let (_, migrated) = deserialize_project_text(&text).unwrap();
        assert!(migrated);
    }
}

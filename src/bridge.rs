//! Типизированная граница Rust/C++ для Qt Widgets.
// Команды FFI принимают скалярные поля форм, чтобы не открывать внутренние типы Rust.
#![allow(clippy::too_many_arguments)]

use std::path::{Path, PathBuf};

use crate::{
    calculate_displacement_components_with_rounding,
    calculate_kinematic_displacement_components_with_rounding,
    calculate_thermal_displacement_components_with_rounding,
    docx_report::{
        build_fem_word_report, build_force_method_word_report_with_diagrams,
        build_unified_word_report_with_force_method_and_diagrams, FemReportSections,
        ForceReportDiagram,
    },
    fem::{FemMember, FemNode, FemProject, FemResult, PointLoad, SupportKind, UnitComponent},
    floor_scheme::FloorScheme,
    force_method::{
        self, ForceMethodRequest, ForceMethodResult, HingeCut, SectionCut, SupportRelease,
    },
    import::{import_csv_directory, import_xlsx, ImportedModel},
    multiply_diagrams, next_node_id,
    project::{
        load_project_from_path, save_fem_word_report_for_path,
        save_force_method_word_report_for_path, save_project_to_path, save_word_report_for_path,
        ProjectData,
    },
    view_state::CanvasViewState,
    Diagram, DiagramKind, EffectsSelection, FiberSide, IntegrationMethod, LocalAxisMode, Node,
    Ordinate, Point, PropertyPreset, PropertyValue, Rigidity, Rod, StiffnessPreset,
    StructuralModel, SupportDirection, SupportMotion, TemperatureLoad, ThermalExpansion,
};

#[cxx::bridge(namespace = "mohr")]
pub mod ffi {
    struct NodeDto {
        index: u32,
        id: String,
        x: f64,
        y: f64,
        support: i32,
        normal_deg: f64,
        fx: f64,
        fy: f64,
        mz: f64,
    }

    struct RodDto {
        index: u32,
        id: String,
        start: u32,
        end: u32,
        hinge_start: bool,
        hinge_end: bool,
        local_axis_inverted: bool,
        local_axis_from_end: bool,
        h: f64,
        ei_preset: i32,
        stiffness_preset: i32,
        alpha_preset: i32,
        qx: f64,
        qy: f64,
        ea: f64,
        ei: f64,
        has_temperature: bool,
        t_upper: f64,
        t_lower: f64,
    }

    #[derive(Clone)]
    struct GeometryNodeDto {
        source_index: i32,
        id: String,
        x: f64,
        y: f64,
        support: i32,
        normal_deg: f64,
        fx: f64,
        fy: f64,
        mz: f64,
    }

    #[derive(Clone)]
    struct GeometryRodDto {
        source_index: i32,
        id: String,
        start: u32,
        end: u32,
        h: f64,
        hinge_start: bool,
        hinge_end: bool,
        qx: f64,
        qy: f64,
        ea: f64,
        ei: f64,
        has_temperature: bool,
        t_upper: f64,
        t_lower: f64,
    }

    #[derive(Clone)]
    struct GeometryPointLoadDto {
        rod: u32,
        xi: f64,
        fx: f64,
        fy: f64,
        mz: f64,
    }

    struct PropertyDto {
        id: u32,
        name: String,
        numeric: bool,
        factor: f64,
        mantissa: f64,
        exponent: i32,
    }

    struct StiffnessPresetDto {
        id: u32,
        name: String,
        numeric: bool,
        factor: f64,
        mantissa: f64,
        exponent: i32,
        area: f64,
        inertia: f64,
        all_analytical: bool,
    }

    struct CurvePointDto {
        rod_index: u32,
        t: f64,
        value: f64,
    }

    struct DiagramDto {
        kind: u8,
        left: f64,
        right: f64,
        q_signed: f64,
        extremum: bool,
    }

    struct EpureSampleDto {
        t: f64,
        first: f64,
        second: f64,
    }

    struct EpureProductDto {
        integral: f64,
        method: u8,
        first_left: f64,
        first_middle: f64,
        first_right: f64,
        second_left: f64,
        second_middle: f64,
        second_right: f64,
        samples: Vec<EpureSampleDto>,
    }

    struct MotionDto {
        node: u32,
        direction: u8,
        normal_deg: f64,
        displacement: f64,
        rx: f64,
        ry: f64,
        rphi: f64,
    }

    struct SettingsDto {
        force: bool,
        thermal: bool,
        kinematic: bool,
        rounding: bool,
        decimals: u8,
        unit_x: bool,
        unit_y: bool,
        unit_phi: bool,
        local_axis_mode: u8,
    }

    struct PointLoadDto {
        rod: u32,
        index: u32,
        xi: f64,
        fx: f64,
        fy: f64,
        mz: f64,
    }

    struct ReactionDto {
        node_index: u32,
        x: f64,
        y: f64,
        mz: f64,
    }

    struct ForceSupportReleaseDto {
        node_index: u32,
        primary_support: i32,
        normal_deg: f64,
    }

    struct ForceHingeCutDto {
        node_index: u32,
        separated_rods: Vec<u32>,
    }

    struct ForceSectionCutDto {
        rod_index: u32,
        position: f64,
    }

    struct ForceMethodOptionsDto {
        educational_rounding: bool,
        check_symmetry: bool,
        include_axial: bool,
        include_force: bool,
        include_thermal: bool,
        include_kinematic: bool,
    }

    struct ForceMethodComponentDto {
        stage: u8,
        label: String,
    }

    struct ForceReportDiagramDto {
        stage: u8,
        unit_case: u32,
        field: u8,
        png: Vec<u8>,
    }

    struct FloorSegmentDto {
        first_node: u32,
        last_node: u32,
        first_rod: u32,
        last_rod: u32,
        ground_rank: u8,
        bending_rank: u8,
        stage: u8,
    }

    struct FloorHingeDto {
        node_index: u32,
        fx: f64,
        fy: f64,
    }

    struct ResultLineDto {
        effect: u8,
        component: u8,
        value: String,
        details: String,
    }

    extern "Rust" {
        type Document;
        fn multiply_epure_pair(
            length: f64,
            first: &DiagramDto,
            second: &DiagramDto,
        ) -> Result<EpureProductDto>;
        type ImportDraft;

        fn new_document() -> Box<Document>;
        fn clone_document(document: &Document) -> Box<Document>;
        fn load_document(path: &str) -> Result<Box<Document>>;
        fn document_path(document: &Document) -> String;
        fn document_migration_warning(document: &Document) -> String;
        fn document_revision(document: &Document) -> u64;
        fn document_target_node(document: &Document) -> u32;
        fn document_nodes(document: &Document) -> Vec<NodeDto>;
        fn document_rods(document: &Document) -> Vec<RodDto>;
        fn document_set_local_axis_inverted(
            document: &mut Document,
            index: u32,
            inverted: bool,
        ) -> Result<()>;
        fn document_set_local_axis_mode(document: &mut Document, mode: u8) -> Result<()>;
        fn document_properties(document: &Document, alpha: bool) -> Vec<PropertyDto>;
        fn document_stiffness_presets(document: &Document) -> Vec<StiffnessPresetDto>;
        fn document_replace_stiffness_presets(
            document: &mut Document,
            presets: Vec<StiffnessPresetDto>,
        ) -> Result<()>;
        fn document_replace_thermal_presets(
            document: &mut Document,
            presets: Vec<PropertyDto>,
        ) -> Result<()>;
        fn document_assign_stiffness_and_alpha(
            document: &mut Document,
            stiffness: Vec<i32>,
            thermal: Vec<i32>,
        ) -> Result<()>;
        fn document_member_stiffness_display(document: &Document, index: u32) -> String;
        fn document_replace_properties(
            document: &mut Document,
            rigidity: Vec<PropertyDto>,
            thermal: Vec<PropertyDto>,
            ei_assignments: Vec<i32>,
            alpha_assignments: Vec<i32>,
        ) -> Result<()>;
        fn document_diagram(document: &Document, rod: u32, field: u8) -> Result<DiagramDto>;
        fn document_motions(document: &Document) -> Vec<MotionDto>;
        fn document_settings(document: &Document) -> SettingsDto;
        fn document_point_loads(document: &Document) -> Vec<PointLoadDto>;
        fn document_manual_curve(document: &Document, field: u8) -> Vec<CurvePointDto>;
        fn document_fem_curve(document: &Document, load_case: u8, field: u8) -> Vec<CurvePointDto>;
        fn document_manual_ordinate(
            document: &Document,
            field: u8,
            rod: u32,
            t: f64,
        ) -> Result<f64>;
        fn document_fem_ordinate(
            document: &Document,
            load_case: u8,
            field: u8,
            rod: u32,
            t: f64,
        ) -> Result<f64>;
        fn document_reactions(document: &Document, load_case: u8) -> Vec<ReactionDto>;
        fn document_fem_details(document: &Document) -> String;
        fn document_force_method_degree(document: &Document) -> String;
        fn document_solve_force_method(
            document: &mut Document,
            supports: Vec<ForceSupportReleaseDto>,
            hinges: Vec<ForceHingeCutDto>,
            member_cuts: Vec<u32>,
            section_cuts: Vec<ForceSectionCutDto>,
            educational_rounding: bool,
            check_symmetry: bool,
            include_axial: bool,
            include_force: bool,
            include_thermal: bool,
            include_kinematic: bool,
        ) -> Result<()>;
        fn document_set_force_method_request(
            document: &mut Document,
            supports: Vec<ForceSupportReleaseDto>,
            hinges: Vec<ForceHingeCutDto>,
            member_cuts: Vec<u32>,
            section_cuts: Vec<ForceSectionCutDto>,
            educational_rounding: bool,
            check_symmetry: bool,
            include_axial: bool,
            include_force: bool,
            include_thermal: bool,
            include_kinematic: bool,
        ) -> Result<()>;
        fn document_force_method_saved_supports(document: &Document)
            -> Vec<ForceSupportReleaseDto>;
        fn document_force_method_saved_hinges(document: &Document) -> Vec<ForceHingeCutDto>;
        fn document_force_method_saved_member_cuts(document: &Document) -> Vec<u32>;
        fn document_force_method_saved_section_cuts(document: &Document)
            -> Vec<ForceSectionCutDto>;
        fn document_force_method_saved_options(document: &Document) -> ForceMethodOptionsDto;
        fn document_force_method_components(document: &Document) -> Vec<ForceMethodComponentDto>;
        fn document_force_method_nodes(document: &Document, unit_case: i32) -> Vec<NodeDto>;
        fn document_force_method_rods(document: &Document) -> Vec<RodDto>;
        fn document_force_method_point_loads(document: &Document) -> Vec<PointLoadDto>;
        fn document_force_method_units(document: &Document) -> Vec<String>;
        fn document_force_method_redundants(document: &Document) -> Vec<f64>;
        fn document_force_method_redundant_component(
            document: &Document,
            stage: u8,
            index: u32,
        ) -> f64;
        fn document_force_method_curve(
            document: &Document,
            stage: u8,
            unit_case: u32,
            field: u8,
        ) -> Vec<CurvePointDto>;
        fn document_force_method_ordinate(
            document: &Document,
            stage: u8,
            unit_case: u32,
            field: u8,
            rod_index: u32,
            t: f64,
            side: u8,
        ) -> Result<f64>;
        fn document_force_method_reactions(
            document: &Document,
            stage: u8,
            unit_case: u32,
        ) -> Vec<ReactionDto>;
        fn document_force_method_details(document: &Document, section: u8) -> String;
        fn document_export_force_method_word(
            document: &Document,
            diagrams: Vec<ForceReportDiagramDto>,
        ) -> Result<String>;
        fn document_solve_floor(document: &mut Document) -> Result<()>;
        fn document_floor_segments(document: &Document) -> Vec<FloorSegmentDto>;
        fn document_floor_hinges(document: &Document) -> Vec<FloorHingeDto>;
        fn document_floor_reactions(document: &Document) -> Vec<ReactionDto>;
        fn document_floor_curve(document: &Document, field: u8) -> Vec<CurvePointDto>;
        fn document_floor_ordinate(document: &Document, field: u8, rod: u32, t: f64)
            -> Result<f64>;
        fn document_floor_details(document: &Document, from_right: bool) -> String;
        fn document_results(document: &Document) -> Result<Vec<ResultLineDto>>;

        fn document_add_node(document: &mut Document, id: &str, x: f64, y: f64) -> Result<()>;
        fn document_set_node(
            document: &mut Document,
            index: u32,
            id: &str,
            x: f64,
            y: f64,
        ) -> Result<()>;
        fn document_remove_node(document: &mut Document, index: u32) -> Result<()>;
        fn document_add_rod(document: &mut Document, id: &str, start: u32, end: u32) -> Result<()>;
        fn document_set_rod(
            document: &mut Document,
            index: u32,
            id: &str,
            start: u32,
            end: u32,
            h: f64,
            hinge_start: bool,
            hinge_end: bool,
            ei_preset: i32,
            alpha_preset: i32,
        ) -> Result<()>;
        fn document_remove_rod(document: &mut Document, index: u32) -> Result<()>;
        fn document_replace_geometry(
            document: &mut Document,
            nodes: Vec<GeometryNodeDto>,
            rods: Vec<GeometryRodDto>,
            point_loads: Vec<GeometryPointLoadDto>,
        ) -> Result<()>;
        fn document_set_target(document: &mut Document, index: u32) -> Result<()>;
        fn document_set_property(
            document: &mut Document,
            alpha: bool,
            id: u32,
            name: &str,
            numeric: bool,
            factor: f64,
            mantissa: f64,
            exponent: i32,
        ) -> Result<()>;
        fn document_remove_property(document: &mut Document, alpha: bool, id: u32) -> Result<()>;
        fn document_set_fem_node(
            document: &mut Document,
            index: u32,
            support: i32,
            normal_deg: f64,
            fx: f64,
            fy: f64,
            mz: f64,
        ) -> Result<()>;
        fn document_set_fem_rod(
            document: &mut Document,
            index: u32,
            qx: f64,
            qy: f64,
            ea: f64,
            ei: f64,
        ) -> Result<()>;
        fn document_add_point_load(
            document: &mut Document,
            rod: u32,
            xi: f64,
            fx: f64,
            fy: f64,
            mz: f64,
        ) -> Result<()>;
        fn document_remove_point_load(document: &mut Document, rod: u32, index: u32) -> Result<()>;
        fn document_set_temperature(
            document: &mut Document,
            rod: u32,
            active: bool,
            upper: f64,
            lower: f64,
        ) -> Result<()>;
        fn document_set_diagram(
            document: &mut Document,
            rod: u32,
            field: u8,
            kind: u8,
            left: f64,
            right: f64,
            q_signed: f64,
            extremum: bool,
        ) -> Result<()>;
        fn document_set_support_motion(
            document: &mut Document,
            node: u32,
            direction: u8,
            normal_deg: f64,
            displacement: f64,
            rx: f64,
            ry: f64,
            rphi: f64,
        ) -> Result<()>;
        fn document_remove_support_motion(
            document: &mut Document,
            node: u32,
            direction: u8,
        ) -> Result<()>;
        fn document_recalculate_kinematic_reactions(document: &mut Document) -> Result<()>;
        fn document_set_effects(
            document: &mut Document,
            force: bool,
            thermal: bool,
            kinematic: bool,
        );
        fn document_set_rounding(document: &mut Document, enabled: bool, decimals: u8);
        fn document_set_unit_selection(document: &mut Document, x: bool, y: bool, phi: bool);
        fn document_solve_fem(document: &mut Document) -> Result<()>;
        fn document_transfer_fem(document: &mut Document) -> Result<()>;
        fn document_save(document: &mut Document, path: &str) -> Result<String>;
        fn document_export_word(
            document: &Document,
            diagrams: Vec<ForceReportDiagramDto>,
        ) -> Result<String>;
        fn document_export_fem_word(document: &Document, section_flags: u8) -> Result<String>;
        fn import_xlsx_draft(path: &str) -> Result<Box<ImportDraft>>;
        fn import_csv_draft(path: &str) -> Result<Box<ImportDraft>>;
        fn import_draft_summary(draft: &ImportDraft) -> String;
        fn import_draft_nodes(draft: &ImportDraft) -> Vec<NodeDto>;
        fn import_draft_rods(draft: &ImportDraft) -> Vec<RodDto>;
        fn document_apply_import(document: &mut Document, draft: Box<ImportDraft>);
    }
}

fn multiply_epure_pair(
    length: f64,
    first: &ffi::DiagramDto,
    second: &ffi::DiagramDto,
) -> Result<ffi::EpureProductDto, String> {
    fn diagram(input: &ffi::DiagramDto) -> Result<Diagram, String> {
        let kind = match input.kind {
            0 => DiagramKind::Constant,
            1 => DiagramKind::Linear,
            2 => DiagramKind::Parabolic,
            _ => return Err("тип эпюры неизвестен".into()),
        };
        if !input.q_signed.is_finite() {
            return Err("q должен быть конечным числом".into());
        }
        let (q, q_fiber) = if kind == DiagramKind::Parabolic {
            (
                Some(input.q_signed.abs()),
                Some(if input.q_signed < 0.0 {
                    FiberSide::UpperOrLeft
                } else {
                    FiberSide::LowerOrRight
                }),
            )
        } else {
            (None, None)
        };
        Diagram::new(
            kind,
            Ordinate::from_signed(input.left)?,
            Ordinate::from_signed(input.right)?,
            q,
            q_fiber,
            false,
        )
    }
    let first = diagram(first)?;
    let second = diagram(second)?;
    let product = multiply_diagrams(length, &first, &second)?;
    let samples = (0..=80)
        .map(|index| {
            let t = index as f64 / 80.0;
            ffi::EpureSampleDto {
                t,
                first: first.value_at(length, t),
                second: second.value_at(length, t),
            }
        })
        .collect();
    Ok(ffi::EpureProductDto {
        integral: product.integral,
        method: match product.method {
            IntegrationMethod::TrapezoidalProduct => 0,
            IntegrationMethod::SimpsonThreePoint => 1,
        },
        first_left: product.first_values[0],
        first_middle: product.first_values[1],
        first_right: product.first_values[2],
        second_left: product.second_values[0],
        second_middle: product.second_values[1],
        second_right: product.second_values[2],
        samples,
    })
}

pub struct Document {
    data: ProjectData,
    path: Option<PathBuf>,
    fem_result: Option<FemResult>,
    force_method_result: Option<ForceMethodResult>,
    floor_result: Option<FloorScheme>,
    revision: u64,
    migration_warning: String,
}

pub struct ImportDraft {
    imported: ImportedModel,
}

fn blank_data() -> ProjectData {
    ProjectData {
        model: StructuralModel::default(),
        fem: FemProject::default(),
        rigidity: Rigidity::Symbolic,
        thermal_expansion: ThermalExpansion::Symbolic,
        effects: EffectsSelection::default(),
        show_values: true,
        view_state: CanvasViewState::default(),
        calculation_rounding: false,
        calculation_decimals: 2,
        force_method_request: None,
    }
}

fn new_document() -> Box<Document> {
    Box::new(Document {
        data: blank_data(),
        path: None,
        fem_result: None,
        force_method_result: None,
        floor_result: None,
        revision: 0,
        migration_warning: String::new(),
    })
}

fn clone_document(document: &Document) -> Box<Document> {
    Box::new(Document {
        data: document.data.clone(),
        path: document.path.clone(),
        fem_result: document.fem_result.clone(),
        force_method_result: document.force_method_result.clone(),
        floor_result: document.floor_result.clone(),
        revision: document.revision,
        migration_warning: document.migration_warning.clone(),
    })
}

fn load_document(path: &str) -> Result<Box<Document>, String> {
    let loaded = load_project_from_path(Path::new(path))?;
    let migration_warning = if loaded.converted_members.is_empty() {
        String::new()
    } else {
        format!(
            "Стержни {} из старого проекта преобразованы в обычные стержни с шарнирами на обоих концах. Проверьте их EA и EI для расчёта МКЭ. Сохранённые варианты основной системы метода сил требуют проверки перед повторным расчётом.",
            loaded.converted_members.join(", ")
        )
    };
    Ok(Box::new(Document {
        data: loaded.data,
        path: Some(loaded.path),
        fem_result: None,
        force_method_result: None,
        floor_result: None,
        revision: 0,
        migration_warning,
    }))
}

fn document_path(document: &Document) -> String {
    document
        .path
        .as_ref()
        .map_or(String::new(), |path| path.to_string_lossy().into_owned())
}

fn document_migration_warning(document: &Document) -> String {
    document.migration_warning.clone()
}

fn document_revision(document: &Document) -> u64 {
    document.revision
}

fn document_target_node(document: &Document) -> u32 {
    document.data.model.target_node as u32
}

fn document_nodes(document: &Document) -> Vec<ffi::NodeDto> {
    document
        .data
        .model
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            let fem = document.data.fem.nodes.get(index);
            ffi::NodeDto {
                index: index as u32,
                id: node.id.clone(),
                x: node.position.x,
                y: node.position.y,
                support: fem.map_or(0, |fem| support_code(fem.support)),
                normal_deg: fem.map_or(90.0, |fem| fem.normal_deg),
                fx: fem.map_or(0.0, |fem| fem.fx),
                fy: fem.map_or(0.0, |fem| fem.fy),
                mz: fem.map_or(0.0, |fem| fem.mz),
            }
        })
        .collect()
}

fn document_rods(document: &Document) -> Vec<ffi::RodDto> {
    document
        .data
        .model
        .rods
        .iter()
        .enumerate()
        .map(|(index, rod)| {
            let fem = document.data.fem.members.get(index);
            ffi::RodDto {
                index: index as u32,
                id: rod.id.clone(),
                start: rod.start_node as u32,
                end: rod.end_node as u32,
                hinge_start: rod.release_start_moment,
                hinge_end: rod.release_end_moment,
                local_axis_inverted: rod.local_axis_inverted,
                local_axis_from_end: document
                    .data
                    .model
                    .local_axis_starts_at_end(rod)
                    .unwrap_or(false),
                h: rod.section_height,
                ei_preset: rod.rigidity_preset_id.map_or(-1, |id| id as i32),
                stiffness_preset: rod.stiffness_preset_id.map_or(-1, |id| id as i32),
                alpha_preset: rod.thermal_preset_id.map_or(-1, |id| id as i32),
                qx: fem.map_or(0.0, |fem| fem.qx),
                qy: fem.map_or(0.0, |fem| fem.qy),
                ea: fem.map_or(0.0, |fem| fem.ea),
                ei: fem.map_or(0.0, |fem| fem.ei),
                has_temperature: rod.temperature.is_some(),
                t_upper: rod.temperature.map_or(0.0, |value| value.upper_or_left),
                t_lower: rod.temperature.map_or(0.0, |value| value.lower_or_right),
            }
        })
        .collect()
}

fn document_properties(document: &Document, alpha: bool) -> Vec<ffi::PropertyDto> {
    let presets = if alpha {
        &document.data.model.thermal_presets
    } else {
        &document.data.model.rigidity_presets
    };
    presets
        .iter()
        .map(|preset| ffi::PropertyDto {
            id: preset.id,
            name: preset.name.clone(),
            numeric: preset.value.numeric,
            factor: preset.value.symbolic_factor,
            mantissa: preset.value.mantissa,
            exponent: preset.value.exponent,
        })
        .collect()
}

fn document_stiffness_presets(document: &Document) -> Vec<ffi::StiffnessPresetDto> {
    document
        .data
        .model
        .stiffness_presets
        .iter()
        .map(|preset| ffi::StiffnessPresetDto {
            id: preset.id,
            name: preset.name.clone(),
            numeric: preset.e.numeric,
            factor: preset.e.symbolic_factor,
            mantissa: preset.e.mantissa,
            exponent: preset.e.exponent,
            area: preset.area,
            inertia: preset.inertia,
            all_analytical: preset.all_analytical,
        })
        .collect()
}

fn convert_property_presets(items: Vec<ffi::PropertyDto>) -> Result<Vec<PropertyPreset>, String> {
    items
        .into_iter()
        .map(|item| {
            let value = PropertyValue {
                numeric: item.numeric,
                symbolic_factor: item.factor,
                mantissa: item.mantissa,
                exponent: item.exponent,
            };
            value.validate()?;
            Ok(PropertyPreset {
                id: item.id,
                name: item.name,
                value,
            })
        })
        .collect()
}

fn validate_catalogue_edit(model: &StructuralModel) -> Result<(), String> {
    if !model.rods.is_empty() {
        return model.validate();
    }
    for (kind, presets) in [
        ("EI", &model.rigidity_presets),
        ("α", &model.thermal_presets),
    ] {
        for (index, preset) in presets.iter().enumerate() {
            if preset.name.trim().is_empty()
                || presets[..index].iter().any(|other| {
                    other.id == preset.id
                        || other.name.trim().eq_ignore_ascii_case(preset.name.trim())
                })
            {
                return Err(format!(
                    "повторяющийся или пустой набор {kind}: {}",
                    preset.name
                ));
            }
            preset.value.validate()?;
        }
    }
    for (index, preset) in model.stiffness_presets.iter().enumerate() {
        if preset.name.trim().is_empty()
            || model.stiffness_presets[..index].iter().any(|other| {
                other.id == preset.id || other.name.trim().eq_ignore_ascii_case(preset.name.trim())
            })
        {
            return Err(format!(
                "повторяющийся или пустой набор E/A/I: {}",
                preset.name
            ));
        }
        preset.validate()?;
    }
    Ok(())
}

fn document_replace_stiffness_presets(
    document: &mut Document,
    presets: Vec<ffi::StiffnessPresetDto>,
) -> Result<(), String> {
    let mut model = document.data.model.clone();
    model.stiffness_presets = presets
        .into_iter()
        .map(|item| {
            let preset = StiffnessPreset {
                id: item.id,
                name: item.name,
                e: PropertyValue {
                    numeric: item.numeric,
                    symbolic_factor: item.factor,
                    mantissa: item.mantissa,
                    exponent: item.exponent,
                },
                area: item.area,
                inertia: item.inertia,
                all_analytical: item.all_analytical,
            };
            preset.validate()?;
            Ok(preset)
        })
        .collect::<Result<Vec<_>, String>>()?;
    validate_catalogue_edit(&model)?;
    document.data.model = model;
    changed(document);
    Ok(())
}

fn document_replace_thermal_presets(
    document: &mut Document,
    presets: Vec<ffi::PropertyDto>,
) -> Result<(), String> {
    let mut model = document.data.model.clone();
    model.thermal_presets = convert_property_presets(presets)?;
    validate_catalogue_edit(&model)?;
    document.data.model = model;
    changed(document);
    Ok(())
}

fn document_assign_stiffness_and_alpha(
    document: &mut Document,
    stiffness: Vec<i32>,
    thermal: Vec<i32>,
) -> Result<(), String> {
    let mut model = document.data.model.clone();
    if stiffness.len() != model.rods.len() || thermal.len() != model.rods.len() {
        return Err("число назначений не совпадает с числом стержней".into());
    }
    for (index, rod) in model.rods.iter_mut().enumerate() {
        rod.stiffness_preset_id = (stiffness[index] >= 0).then_some(stiffness[index] as u32);
        rod.thermal_preset_id = (thermal[index] >= 0).then_some(thermal[index] as u32);
    }
    model.validate()?;
    document.data.model = model;
    changed(document);
    Ok(())
}

fn document_member_stiffness_display(document: &Document, index: u32) -> String {
    let Some(rod) = document.data.model.rods.get(index as usize) else {
        return "стержень не найден".into();
    };
    let fem = document.data.fem.members.get(index as usize);
    let ea = document
        .data
        .model
        .effective_member_ea(rod, fem.map_or(0.0, |item| item.ea));
    let ei = document
        .data
        .model
        .effective_member_ei(rod, fem.map_or(0.0, |item| item.ei));
    match (ea, ei) {
        (Ok((ea, ea_numeric)), Ok((ei, ei_numeric))) => {
            let all_analytical = rod.stiffness_preset_id.is_some_and(|id| {
                document
                    .data
                    .model
                    .stiffness_presets
                    .iter()
                    .any(|preset| preset.id == id && preset.all_analytical)
            });
            let ea_symbol = if all_analytical {
                "·E₀A₀"
            } else if ea_numeric {
                ""
            } else {
                "·E₀"
            };
            let ei_symbol = if all_analytical {
                "·E₀I₀"
            } else if ei_numeric {
                ""
            } else if rod.stiffness_preset_id.is_some() {
                "·E₀"
            } else {
                "·EI₀"
            };
            if rod.stiffness_preset_id.is_some() && ei_numeric {
                format!("EA={ea:.2}; EI МКЭ={:.2}; EI МС={ei:.2}", ei * 1.0e-4)
            } else {
                format!("EA={ea:.2}{ea_symbol}; EI={ei:.2}{ei_symbol}")
            }
        }
        (Err(error), _) | (_, Err(error)) => error,
    }
}

fn document_replace_properties(
    document: &mut Document,
    rigidity: Vec<ffi::PropertyDto>,
    thermal: Vec<ffi::PropertyDto>,
    ei_assignments: Vec<i32>,
    alpha_assignments: Vec<i32>,
) -> Result<(), String> {
    let mut model = document.data.model.clone();
    if ei_assignments.len() != model.rods.len() || alpha_assignments.len() != model.rods.len() {
        return Err("число назначений не совпадает с числом стержней".into());
    }
    model.rigidity_presets = convert_property_presets(rigidity)?;
    model.thermal_presets = convert_property_presets(thermal)?;
    for (index, rod) in model.rods.iter_mut().enumerate() {
        rod.rigidity_preset_id =
            (ei_assignments[index] >= 0).then_some(ei_assignments[index] as u32);
        rod.thermal_preset_id =
            (alpha_assignments[index] >= 0).then_some(alpha_assignments[index] as u32);
    }
    model.validate()?;
    document.data.model = model;
    document.data.fem.reconcile(&document.data.model);
    changed(document);
    Ok(())
}

fn document_diagram(document: &Document, rod: u32, field: u8) -> Result<ffi::DiagramDto, String> {
    let rod = document
        .data
        .model
        .rods
        .get(rod as usize)
        .ok_or("стержень не найден")?;
    let diagram = selected_diagram(rod, field).ok_or("неизвестная эпюра")?;
    let reverse = document.data.model.local_axis_starts_at_end(rod)?;
    let sign = if reverse && matches!(field, 0 | 3 | 4 | 5) {
        -1.0
    } else {
        1.0
    };
    let (left, right) = if reverse {
        (sign * diagram.right_value(), sign * diagram.left_value())
    } else {
        (diagram.left_value(), diagram.right_value())
    };
    Ok(ffi::DiagramDto {
        kind: match diagram.kind {
            DiagramKind::Constant => 0,
            DiagramKind::Linear => 1,
            DiagramKind::Parabolic => 2,
        },
        left,
        right,
        q_signed: sign * diagram.q.unwrap_or(0.0) * diagram.q_fiber.map_or(0.0, FiberSide::sign),
        extremum: diagram.has_extremum,
    })
}

fn document_motions(document: &Document) -> Vec<ffi::MotionDto> {
    document
        .data
        .model
        .supports
        .iter()
        .map(|motion| ffi::MotionDto {
            node: motion.node as u32,
            direction: match motion.direction {
                SupportDirection::Horizontal => 0,
                SupportDirection::Vertical => 1,
                SupportDirection::Rotation => 2,
                SupportDirection::Normal => 3,
            },
            normal_deg: motion.normal_deg,
            displacement: motion.displacement,
            rx: motion.unit_x_reaction,
            ry: motion.unit_y_reaction,
            rphi: motion.unit_rotation_reaction,
        })
        .collect()
}

fn document_settings(document: &Document) -> ffi::SettingsDto {
    ffi::SettingsDto {
        force: document.data.effects.force,
        thermal: document.data.effects.thermal,
        kinematic: document.data.effects.kinematic,
        rounding: document.data.calculation_rounding,
        decimals: document.data.calculation_decimals,
        unit_x: document.data.fem.units.x,
        unit_y: document.data.fem.units.y,
        unit_phi: document.data.fem.units.rotation,
        local_axis_mode: match document.data.model.local_axis_mode {
            LocalAxisMode::EndpointOrder => 0,
            LocalAxisMode::RightOrUp => 1,
        },
    }
}

fn document_point_loads(document: &Document) -> Vec<ffi::PointLoadDto> {
    document
        .data
        .fem
        .members
        .iter()
        .enumerate()
        .flat_map(|(rod, member)| {
            member
                .point_loads
                .iter()
                .enumerate()
                .map(move |(index, load)| ffi::PointLoadDto {
                    rod: rod as u32,
                    index: index as u32,
                    xi: load.xi,
                    fx: load.fx,
                    fy: load.fy,
                    mz: load.mz,
                })
        })
        .collect()
}

fn selected_diagram(rod: &Rod, field: u8) -> Option<&Diagram> {
    match field {
        0 => Some(&rod.load_diagram),
        1 => Some(&rod.normal_diagram),
        2 => Some(&rod.shear_diagram),
        3 => Some(&rod.unit_x_diagram),
        4 => Some(&rod.unit_y_diagram),
        5 => Some(&rod.unit_rotation_diagram),
        6 => Some(&rod.unit_normal_x_diagram),
        7 => Some(&rod.unit_normal_y_diagram),
        8 => Some(&rod.unit_normal_rotation_diagram),
        _ => None,
    }
}

fn selected_diagram_mut(rod: &mut Rod, field: u8) -> Option<&mut Diagram> {
    match field {
        0 => Some(&mut rod.load_diagram),
        1 => Some(&mut rod.normal_diagram),
        2 => Some(&mut rod.shear_diagram),
        3 => Some(&mut rod.unit_x_diagram),
        4 => Some(&mut rod.unit_y_diagram),
        5 => Some(&mut rod.unit_rotation_diagram),
        6 => Some(&mut rod.unit_normal_x_diagram),
        7 => Some(&mut rod.unit_normal_y_diagram),
        8 => Some(&mut rod.unit_normal_rotation_diagram),
        _ => None,
    }
}

fn document_manual_curve(document: &Document, field: u8) -> Vec<ffi::CurvePointDto> {
    document
        .data
        .model
        .rods
        .iter()
        .enumerate()
        .flat_map(|(index, rod)| {
            let length = document.data.model.rod_length(rod).unwrap_or(1.0);
            let reverse = document
                .data
                .model
                .local_axis_starts_at_end(rod)
                .unwrap_or(false);
            let sign = if reverse && matches!(field, 0 | 3 | 4 | 5) {
                -1.0
            } else {
                1.0
            };
            selected_diagram(rod, field)
                .into_iter()
                .flat_map(move |diagram| {
                    (0..=40).map(move |sample| {
                        let t = sample as f64 / 40.0;
                        ffi::CurvePointDto {
                            rod_index: index as u32,
                            t,
                            value: sign * diagram.value_at(length, t),
                        }
                    })
                })
        })
        .collect()
}

fn document_manual_ordinate(
    document: &Document,
    field: u8,
    rod: u32,
    t: f64,
) -> Result<f64, String> {
    if !t.is_finite() || !(0.0..=1.0).contains(&t) {
        return Err("сечение вне стержня".into());
    }
    let rod = document
        .data
        .model
        .rods
        .get(rod as usize)
        .ok_or("стержень не найден")?;
    let diagram = selected_diagram(rod, field).ok_or("неизвестная эпюра")?;
    let length = document.data.model.rod_length(rod)?;
    let reverse = document.data.model.local_axis_starts_at_end(rod)?;
    let sign = if reverse && matches!(field, 0 | 3 | 4 | 5) {
        -1.0
    } else {
        1.0
    };
    Ok(sign * diagram.value_at(length, t))
}

fn fem_case(document: &Document, load_case: u8) -> Option<&crate::fem::LoadCaseResult> {
    let result = document.fem_result.as_ref()?;
    if load_case == 0 {
        return Some(&result.actual);
    }
    let component = match load_case {
        1 => UnitComponent::X,
        2 => UnitComponent::Y,
        3 => UnitComponent::Rotation,
        _ => return None,
    };
    result
        .units
        .iter()
        .find(|unit| unit.component == component)
        .map(|unit| &unit.result)
}

fn document_fem_curve(document: &Document, load_case: u8, field: u8) -> Vec<ffi::CurvePointDto> {
    let Some(case) = fem_case(document, load_case) else {
        return Vec::new();
    };
    case.members
        .iter()
        .enumerate()
        .flat_map(|(index, member)| {
            let reversed = document
                .data
                .model
                .rods
                .get(index)
                .and_then(|rod| document.data.model.local_axis_starts_at_end(rod).ok())
                .unwrap_or(false);
            (0..=80).map(move |sample| {
                let t = sample as f64 / 80.0;
                let section = member.at(member.length * if reversed { 1.0 - t } else { t });
                ffi::CurvePointDto {
                    rod_index: index as u32,
                    t,
                    value: match field {
                        1 => section.n,
                        2 => section.q,
                        _ => section.m,
                    },
                }
            })
        })
        .collect()
}

fn document_fem_ordinate(
    document: &Document,
    load_case: u8,
    field: u8,
    rod: u32,
    t: f64,
) -> Result<f64, String> {
    if !t.is_finite() || !(0.0..=1.0).contains(&t) {
        return Err("сечение вне стержня".into());
    }
    let case = fem_case(document, load_case).ok_or("система МКЭ не рассчитана")?;
    let member = case.members.get(rod as usize).ok_or("стержень не найден")?;
    let model_rod = document
        .data
        .model
        .rods
        .get(rod as usize)
        .ok_or("стержень не найден")?;
    let reverse = document.data.model.local_axis_starts_at_end(model_rod)?;
    let section = member.at(member.length * if reverse { 1.0 - t } else { t });
    match field {
        0 => Ok(section.m),
        1 => Ok(section.n),
        2 => Ok(section.q),
        _ => Err("неизвестная эпюра МКЭ".into()),
    }
}

fn document_reactions(document: &Document, load_case: u8) -> Vec<ffi::ReactionDto> {
    fem_case(document, load_case)
        .into_iter()
        .flat_map(|case| case.reactions.iter().enumerate())
        .map(|(index, reaction)| ffi::ReactionDto {
            node_index: index as u32,
            x: reaction[0],
            y: reaction[1],
            mz: reaction[2],
        })
        .collect()
}

fn document_fem_details(document: &Document) -> String {
    let Some(result) = &document.fem_result else {
        return "Расчёт МКЭ ещё не выполнен".into();
    };
    let mut text = format!(
        "Степеней свободы: {}. Опорных связей: {}. Режим жёсткости: {:?}.\n",
        result.total_dof, result.constraints, result.stiffness_mode
    );
    let mut append_case = |label: &str, case: &crate::fem::LoadCaseResult| {
        text.push_str(&format!("\n{label}\n"));
        for (index, reaction) in case.reactions.iter().enumerate() {
            let [x, y, mz] = *reaction;
            if x.abs() > 1.0e-9 || y.abs() > 1.0e-9 || mz.abs() > 1.0e-9 {
                text.push_str(&format!(
                    "Реакция {}: Rx={}, Ry={}, Mz={}\n",
                    document.data.model.nodes[index].id,
                    crate::format_number(x),
                    crate::format_number(y),
                    crate::format_number(mz)
                ));
            }
        }
        for (index, member) in case.members.iter().enumerate() {
            let rod = &document.data.model.rods[index];
            let name = &rod.id;
            let (from, to) = if document
                .data
                .model
                .local_axis_starts_at_end(rod)
                .unwrap_or(false)
            {
                (rod.end_node, rod.start_node)
            } else {
                (rod.start_node, rod.end_node)
            };
            let [n, q, m] = member.calculation_formulas();
            text.push_str(&format!(
                "\nСтержень {name}, местная X: {} → {}, L={}\nN(x) = {n}\nQ(x) = {q}\nM(x) = {m}\n",
                document.data.model.nodes[from].id,
                document.data.model.nodes[to].id,
                crate::format_number(member.length)
            ));
            for (point, forces) in member.calculation_samples() {
                text.push_str(&format!(
                    "  {point}: N={}, Q={}, M={}\n",
                    crate::format_number(forces.n),
                    crate::format_number(forces.q),
                    crate::format_number(forces.m)
                ));
            }
        }
    };
    append_case("Грузовая система", &result.actual);
    for unit in &result.units {
        append_case(
            &format!("Единичная система {}", unit.component.label()),
            &unit.result,
        );
    }
    text
}

fn document_force_method_degree(document: &Document) -> String {
    match force_method::redundancy_count(&document.data.model, &document.data.fem) {
        Ok(count) if count > 0 => {
            format!("Лишних связей: {count}. Выберите {count} заменяющих усилий.")
        }
        Ok(0) => "Схема статически определима: лишних связей нет.".into(),
        Ok(count) => format!(
            "Недостающих связей: {}. Проверьте устойчивость схемы.",
            -count
        ),
        Err(error) => error,
    }
}

fn force_method_request_from_dtos(
    document: &Document,
    supports: Vec<ffi::ForceSupportReleaseDto>,
    hinges: Vec<ffi::ForceHingeCutDto>,
    member_cuts: Vec<u32>,
    section_cuts: Vec<ffi::ForceSectionCutDto>,
    educational_rounding: bool,
    check_symmetry: bool,
    include_axial: bool,
    include_force: bool,
    include_thermal: bool,
    include_kinematic: bool,
) -> Result<ForceMethodRequest, String> {
    let support_releases = supports
        .into_iter()
        .map(|release| {
            let node_id = document
                .data
                .model
                .nodes
                .get(release.node_index as usize)
                .ok_or("Не найдена опора основной системы")?
                .id
                .clone();
            Ok(SupportRelease {
                node_id,
                primary_support: support_from_code(release.primary_support)?,
                primary_normal_deg: release.normal_deg,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let hinge_cuts = hinges
        .into_iter()
        .map(|cut| {
            let node_id = document
                .data
                .model
                .nodes
                .get(cut.node_index as usize)
                .ok_or("Не найден разрезаемый шарнир")?
                .id
                .clone();
            let separated_rods = cut
                .separated_rods
                .into_iter()
                .map(|index| {
                    document
                        .data
                        .model
                        .rods
                        .get(index as usize)
                        .map(|rod| rod.id.clone())
                        .ok_or_else(|| format!("Не найден стержень {index}"))
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(HingeCut {
                node_id,
                separated_rods,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let request = ForceMethodRequest {
        support_releases,
        hinge_cuts,
        member_cuts: member_cuts
            .into_iter()
            .map(|index| {
                document
                    .data
                    .model
                    .rods
                    .get(index as usize)
                    .map(|rod| rod.id.clone())
                    .ok_or_else(|| format!("Стержень с индексом {index} не найден"))
            })
            .collect::<Result<Vec<_>, _>>()?,
        section_cuts: section_cuts
            .into_iter()
            .map(|cut| {
                let rod_id = document
                    .data
                    .model
                    .rods
                    .get(cut.rod_index as usize)
                    .ok_or_else(|| format!("Стержень с индексом {} не найден", cut.rod_index))?
                    .id
                    .clone();
                Ok(SectionCut {
                    rod_id,
                    position: cut.position,
                })
            })
            .collect::<Result<Vec<_>, String>>()?,
        educational_rounding,
        check_symmetry,
        include_axial,
        include_force,
        include_thermal,
        include_kinematic,
    };
    Ok(request)
}

fn document_set_force_method_request(
    document: &mut Document,
    supports: Vec<ffi::ForceSupportReleaseDto>,
    hinges: Vec<ffi::ForceHingeCutDto>,
    member_cuts: Vec<u32>,
    section_cuts: Vec<ffi::ForceSectionCutDto>,
    educational_rounding: bool,
    check_symmetry: bool,
    include_axial: bool,
    include_force: bool,
    include_thermal: bool,
    include_kinematic: bool,
) -> Result<(), String> {
    let request = force_method_request_from_dtos(
        document,
        supports,
        hinges,
        member_cuts,
        section_cuts,
        educational_rounding,
        check_symmetry,
        include_axial,
        include_force,
        include_thermal,
        include_kinematic,
    )?;
    if document.data.force_method_request.as_ref() != Some(&request) {
        document.force_method_result = None;
    }
    document.data.force_method_request = Some(request);
    Ok(())
}

fn document_solve_force_method(
    document: &mut Document,
    supports: Vec<ffi::ForceSupportReleaseDto>,
    hinges: Vec<ffi::ForceHingeCutDto>,
    member_cuts: Vec<u32>,
    section_cuts: Vec<ffi::ForceSectionCutDto>,
    educational_rounding: bool,
    check_symmetry: bool,
    include_axial: bool,
    include_force: bool,
    include_thermal: bool,
    include_kinematic: bool,
) -> Result<(), String> {
    document_set_force_method_request(
        document,
        supports,
        hinges,
        member_cuts,
        section_cuts,
        educational_rounding,
        check_symmetry,
        include_axial,
        include_force,
        include_thermal,
        include_kinematic,
    )?;
    document.data.fem.reconcile(&document.data.model);
    let request = document
        .data
        .force_method_request
        .as_ref()
        .ok_or("не выбрана основная система")?;
    document.force_method_result = Some(force_method::calculate_with_expansion(
        &document.data.model,
        &document.data.fem,
        request,
        document.data.thermal_expansion,
    )?);
    Ok(())
}

fn document_force_method_saved_supports(document: &Document) -> Vec<ffi::ForceSupportReleaseDto> {
    document
        .data
        .force_method_request
        .as_ref()
        .map_or_else(Vec::new, |request| {
            request
                .support_releases
                .iter()
                .filter_map(|release| {
                    document
                        .data
                        .model
                        .nodes
                        .iter()
                        .position(|node| node.id == release.node_id)
                        .map(|index| ffi::ForceSupportReleaseDto {
                            node_index: index as u32,
                            primary_support: support_code(release.primary_support),
                            normal_deg: release.primary_normal_deg,
                        })
                })
                .collect()
        })
}

fn document_force_method_saved_hinges(document: &Document) -> Vec<ffi::ForceHingeCutDto> {
    document
        .data
        .force_method_request
        .as_ref()
        .map_or_else(Vec::new, |request| {
            request
                .hinge_cuts
                .iter()
                .filter_map(|cut| {
                    let node_index = document
                        .data
                        .model
                        .nodes
                        .iter()
                        .position(|node| node.id == cut.node_id)?;
                    let separated_rods = cut
                        .separated_rods
                        .iter()
                        .filter_map(|id| {
                            document
                                .data
                                .model
                                .rods
                                .iter()
                                .position(|rod| rod.id == *id)
                                .map(|index| index as u32)
                        })
                        .collect();
                    Some(ffi::ForceHingeCutDto {
                        node_index: node_index as u32,
                        separated_rods,
                    })
                })
                .collect()
        })
}

fn document_force_method_saved_member_cuts(document: &Document) -> Vec<u32> {
    document
        .data
        .force_method_request
        .as_ref()
        .map_or_else(Vec::new, |request| {
            request
                .member_cuts
                .iter()
                .filter_map(|id| {
                    document
                        .data
                        .model
                        .rods
                        .iter()
                        .position(|rod| rod.id == *id)
                        .map(|index| index as u32)
                })
                .collect()
        })
}

fn document_force_method_saved_section_cuts(document: &Document) -> Vec<ffi::ForceSectionCutDto> {
    document
        .data
        .force_method_request
        .as_ref()
        .map_or_else(Vec::new, |request| {
            request
                .section_cuts
                .iter()
                .filter_map(|cut| {
                    document
                        .data
                        .model
                        .rods
                        .iter()
                        .position(|rod| rod.id == cut.rod_id)
                        .map(|index| ffi::ForceSectionCutDto {
                            rod_index: index as u32,
                            position: cut.position,
                        })
                })
                .collect()
        })
}

fn document_force_method_saved_options(document: &Document) -> ffi::ForceMethodOptionsDto {
    let request = document.data.force_method_request.as_ref();
    ffi::ForceMethodOptionsDto {
        educational_rounding: request.is_some_and(|request| request.educational_rounding),
        check_symmetry: request.is_some_and(|request| request.check_symmetry),
        include_axial: request.is_some_and(|request| request.include_axial),
        include_force: request.is_none_or(|request| request.include_force),
        include_thermal: request.is_some_and(|request| request.include_thermal),
        include_kinematic: request.is_some_and(|request| request.include_kinematic),
    }
}

fn document_force_method_components(document: &Document) -> Vec<ffi::ForceMethodComponentDto> {
    let mut components = vec![ffi::ForceMethodComponentDto {
        stage: 2,
        label: "Численный вклад".into(),
    }];
    if let Some(result) = &document.force_method_result {
        if result.stiffness_case.is_some() {
            components.push(ffi::ForceMethodComponentDto {
                stage: 5,
                label: format!(
                    "Коэффициент при {}: температура и смещения опор",
                    result.symbolic_ei_base
                ),
            });
        }
        if result.symbolic_case.is_some() {
            components.push(ffi::ForceMethodComponentDto {
                stage: 6,
                label: if result.symbolic_ei {
                    format!("Коэффициент при α₀{}", result.symbolic_ei_base)
                } else {
                    "Коэффициент при α₀".into()
                },
            });
        }
    }
    components
}

fn document_force_method_nodes(document: &Document, unit_case: i32) -> Vec<ffi::NodeDto> {
    let Some(result) = &document.force_method_result else {
        return document_nodes(document);
    };
    result
        .primary_model
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            let source = &result.primary_input.nodes[index];
            let mut load = [source.fx, source.fy, source.mz];
            if unit_case >= 0 {
                load = [0.0; 3];
                if let Some(action) = result.actions.get(unit_case as usize) {
                    for applied in &action.applied {
                        if applied.node == index {
                            load[0] += applied.fx;
                            load[1] += applied.fy;
                            load[2] += applied.mz;
                        }
                    }
                }
            } else if unit_case == -3 {
                load = [0.0; 3];
                for action in &result.actions {
                    for applied in &action.applied {
                        if applied.node == index {
                            load[0] += applied.fx;
                            load[1] += applied.fy;
                            load[2] += applied.mz;
                        }
                    }
                }
            } else if unit_case == -1 {
                load = [0.0; 3];
            }
            ffi::NodeDto {
                index: index as u32,
                id: node.id.clone(),
                x: node.position.x,
                y: node.position.y,
                support: support_code(source.support),
                normal_deg: source.normal_deg,
                fx: load[0],
                fy: load[1],
                mz: load[2],
            }
        })
        .collect()
}

fn document_force_method_rods(document: &Document) -> Vec<ffi::RodDto> {
    let Some(result) = &document.force_method_result else {
        return document_rods(document);
    };
    result
        .primary_model
        .rods
        .iter()
        .enumerate()
        .map(|(index, rod)| {
            let member = &result.primary_input.members[index];
            ffi::RodDto {
                index: index as u32,
                id: rod.id.clone(),
                start: rod.start_node as u32,
                end: rod.end_node as u32,
                hinge_start: rod.release_start_moment,
                hinge_end: rod.release_end_moment,
                local_axis_inverted: rod.local_axis_inverted,
                local_axis_from_end: result
                    .primary_model
                    .local_axis_starts_at_end(rod)
                    .unwrap_or(false),
                h: rod.section_height,
                ei_preset: rod.rigidity_preset_id.map_or(-1, |id| id as i32),
                stiffness_preset: rod.stiffness_preset_id.map_or(-1, |id| id as i32),
                alpha_preset: rod.thermal_preset_id.map_or(-1, |id| id as i32),
                qx: member.qx,
                qy: member.qy,
                ea: member.ea,
                ei: member.ei,
                has_temperature: rod.temperature.is_some(),
                t_upper: rod.temperature.map_or(0.0, |value| value.upper_or_left),
                t_lower: rod.temperature.map_or(0.0, |value| value.lower_or_right),
            }
        })
        .collect()
}

fn document_force_method_point_loads(document: &Document) -> Vec<ffi::PointLoadDto> {
    let Some(result) = &document.force_method_result else {
        return document_point_loads(document);
    };
    result
        .primary_input
        .members
        .iter()
        .enumerate()
        .flat_map(|(rod, member)| {
            member
                .point_loads
                .iter()
                .enumerate()
                .map(move |(index, load)| ffi::PointLoadDto {
                    rod: rod as u32,
                    index: index as u32,
                    xi: load.xi,
                    fx: load.fx,
                    fy: load.fy,
                    mz: load.mz,
                })
        })
        .collect()
}

fn document_force_method_units(document: &Document) -> Vec<String> {
    document
        .force_method_result
        .as_ref()
        .map_or_else(Vec::new, |result| {
            result
                .actions
                .iter()
                .map(|action| action.label.clone())
                .collect()
        })
}

fn document_force_method_redundants(document: &Document) -> Vec<f64> {
    document
        .force_method_result
        .as_ref()
        .map_or_else(Vec::new, |result| result.redundants.clone())
}

fn document_force_method_redundant_component(document: &Document, stage: u8, index: u32) -> f64 {
    let Some(result) = &document.force_method_result else {
        return 0.0;
    };
    match stage {
        3 => result.redundants.get(index as usize),
        8 => result.stiffness_redundants.get(index as usize),
        9 => result.symbolic_redundants.get(index as usize),
        _ => None,
    }
    .copied()
    .unwrap_or(0.0)
}

fn force_method_case(
    result: &ForceMethodResult,
    stage: u8,
    unit_case: u32,
) -> Option<&crate::fem::LoadCaseResult> {
    match stage {
        0 => Some(&result.primary_actual),
        1 => result.unit_cases.get(unit_case as usize),
        2 => Some(&result.final_case),
        5 => result.stiffness_case.as_ref(),
        6 => result.symbolic_case.as_ref(),
        _ => None,
    }
}

fn force_method_display_case(
    result: &ForceMethodResult,
    stage: u8,
    unit_case: u32,
) -> Option<(std::borrow::Cow<'_, crate::fem::LoadCaseResult>, f64)> {
    use std::borrow::Cow;
    let index = unit_case as usize;
    match stage {
        0..=2 | 5 | 6 => {
            force_method_case(result, stage, unit_case).map(|case| (Cow::Borrowed(case), 1.0))
        }
        3 => Some((
            Cow::Borrowed(result.unit_cases.get(index)?),
            *result.redundants.get(index)?,
        )),
        8 => Some((
            Cow::Borrowed(result.unit_cases.get(index)?),
            *result.stiffness_redundants.get(index)?,
        )),
        9 => Some((
            Cow::Borrowed(result.unit_cases.get(index)?),
            *result.symbolic_redundants.get(index)?,
        )),
        4 if index == 0 => Some((Cow::Borrowed(&result.primary_actual), 1.0)),
        4 if index == result.unit_cases.len() => Some((Cow::Borrowed(&result.final_case), 1.0)),
        4 if index < result.unit_cases.len() => Some((
            Cow::Owned(
                force_method::combine_cases(
                    &result.primary_actual,
                    &result.unit_cases[..index],
                    &result.redundants[..index],
                )
                .ok()?,
            ),
            1.0,
        )),
        7 => Some((
            Cow::Owned(
                force_method::combine_cases(
                    result.unit_cases.first()?,
                    &result.unit_cases[1..],
                    &vec![1.0; result.unit_cases.len() - 1],
                )
                .ok()?,
            ),
            1.0,
        )),
        10 | 11 if index <= result.unit_cases.len() => {
            let mut zero = result.primary_actual.clone();
            for member in &mut zero.members {
                member.end_forces = [0.0; 6];
                member.qx_local = 0.0;
                member.qy_local = 0.0;
                member.point_loads_local.clear();
            }
            for reaction in &mut zero.reactions {
                *reaction = [0.0; 3];
            }
            for displacement in &mut zero.displacements {
                *displacement = [0.0; 3];
            }
            let values = if stage == 10 {
                &result.stiffness_redundants
            } else {
                &result.symbolic_redundants
            };
            Some((
                Cow::Owned(
                    force_method::combine_cases(
                        &zero,
                        &result.unit_cases[..index],
                        &values[..index],
                    )
                    .ok()?,
                ),
                1.0,
            ))
        }
        _ => None,
    }
}

fn document_force_method_curve(
    document: &Document,
    stage: u8,
    unit_case: u32,
    field: u8,
) -> Vec<ffi::CurvePointDto> {
    let Some(result) = &document.force_method_result else {
        return Vec::new();
    };
    let Some((case, multiplier)) = force_method_display_case(result, stage, unit_case) else {
        return Vec::new();
    };
    let mut curve = case
        .members
        .iter()
        .enumerate()
        .filter(|(index, _)| (stage >= 2 && stage != 7) || !result.cut_members.contains(index))
        .flat_map(|(index, member)| {
            let reversed = result
                .primary_model
                .rods
                .get(index)
                .and_then(|rod| result.primary_model.local_axis_starts_at_end(rod).ok())
                .unwrap_or(false);
            let mut positions = (0..=80)
                .map(|sample| (sample as f64 / 80.0, 1_u8))
                .collect::<Vec<_>>();
            for load in &member.point_loads_local {
                let t = if reversed { 1.0 - load.xi } else { load.xi };
                if t > 0.0 && t < 1.0 {
                    positions.push((t, 0));
                    positions.push((t, 2));
                }
            }
            positions.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            positions.into_iter().map(move |(t, side)| {
                let x = member.length * if reversed { 1.0 - t } else { t };
                let sample_x = if side == 0 {
                    (x - if reversed { -1.0 } else { 1.0 } * 1e-8 * member.length)
                        .clamp(0.0, member.length)
                } else {
                    x
                };
                let section = member.at(sample_x);
                let (rod_index, diagram_t) = if stage >= 2 && stage != 7 {
                    result
                        .section_cuts
                        .iter()
                        .find_map(|cut| {
                            if index == cut.left_rod {
                                Some((cut.rod_index, t * cut.position))
                            } else if index == cut.right_rod {
                                Some((cut.rod_index, cut.position + t * (1.0 - cut.position)))
                            } else {
                                None
                            }
                        })
                        .unwrap_or((index, t))
                } else {
                    (index, t)
                };
                ffi::CurvePointDto {
                    rod_index: rod_index as u32,
                    t: diagram_t,
                    value: multiplier
                        * match field {
                            1 => section.n,
                            2 => section.q,
                            _ => section.m,
                        },
                }
            })
        })
        .collect::<Vec<_>>();
    curve.sort_by(|a, b: &ffi::CurvePointDto| {
        a.rod_index.cmp(&b.rod_index).then(a.t.total_cmp(&b.t))
    });
    curve
}

fn document_force_method_ordinate(
    document: &Document,
    stage: u8,
    unit_case: u32,
    field: u8,
    rod_index: u32,
    t: f64,
    side: u8,
) -> Result<f64, String> {
    let result = document
        .force_method_result
        .as_ref()
        .ok_or("Расчёт методом сил ещё не выполнен")?;
    let (case, multiplier) = force_method_display_case(result, stage, unit_case)
        .ok_or("Запрошенная система метода сил не найдена")?;
    if !t.is_finite() || !(0.0..=1.0).contains(&t) {
        return Err("Положение сечения должно быть от 0 до 1".into());
    }
    if side > 1 {
        return Err("Неизвестная сторона сечения".into());
    }
    let mut index = rod_index as usize;
    let mut local_t = t;
    if let Some(cut) = result
        .section_cuts
        .iter()
        .find(|cut| cut.rod_index == index)
    {
        if t < cut.position - 1e-10 || ((t - cut.position).abs() <= 1e-10 && side == 0) {
            index = cut.left_rod;
            local_t = (t / cut.position).clamp(0.0, 1.0);
        } else {
            index = cut.right_rod;
            local_t = ((t - cut.position) / (1.0 - cut.position)).clamp(0.0, 1.0);
        }
    }
    let member = case.members.get(index).ok_or("Стержень не найден")?;
    let rod = result
        .primary_model
        .rods
        .get(index)
        .ok_or("Стержень не найден")?;
    let reversed = result.primary_model.local_axis_starts_at_end(rod)?;
    let mut x = member.length * if reversed { 1.0 - local_t } else { local_t };
    let has_point_load = result
        .primary_actual
        .members
        .get(index)
        .is_some_and(|primary| {
            primary
                .point_loads_local
                .iter()
                .any(|load| member.length > 0.0 && (load.xi - x / member.length).abs() < 1e-10)
        });
    if member.length > 0.0 && has_point_load {
        let direction = (if side == 0 { -1.0 } else { 1.0 }) * (if reversed { -1.0 } else { 1.0 });
        x = (x + direction * member.length * 1e-8).clamp(0.0, member.length);
    }
    let section = member.at(x);
    Ok(multiplier
        * match field {
            1 => section.n,
            2 => section.q,
            _ => section.m,
        })
}

fn document_force_method_reactions(
    document: &Document,
    stage: u8,
    unit_case: u32,
) -> Vec<ffi::ReactionDto> {
    let Some(result) = &document.force_method_result else {
        return Vec::new();
    };
    let Some((case, multiplier)) = force_method_display_case(result, stage, unit_case) else {
        return Vec::new();
    };
    case.reactions
        .iter()
        .enumerate()
        .map(|(index, [x, y, mz])| ffi::ReactionDto {
            node_index: index as u32,
            x: *x * multiplier,
            y: *y * multiplier,
            mz: *mz * multiplier,
        })
        .collect()
}

fn document_force_method_details(document: &Document, section: u8) -> String {
    let Some(result) = &document.force_method_result else {
        return "Расчёт методом сил ещё не выполнен".into();
    };
    let fmt = |value: f64| {
        if result.educational_rounding {
            if value.abs() < 0.005 {
                "0.00".to_string()
            } else {
                format!("{value:.2}")
            }
        } else if value != 0.0 && value.abs() < 5.0e-13 {
            format!("{value:.2e}")
        } else {
            crate::format_number(value)
        }
    };
    match section {
        6 => {
            let subscript = |value: usize| {
                const DIGITS: [&str; 10] = ["₀", "₁", "₂", "₃", "₄", "₅", "₆", "₇", "₈", "₉"];
                value.to_string().chars()
                    .map(|digit| DIGITS[digit.to_digit(10).unwrap() as usize])
                    .collect::<String>()
            };
            let mut rows = Vec::with_capacity(result.equations.len());
            for (index, equation) in result.equations.iter().enumerate() {
                let brace = if result.equations.len() == 1 {
                    "{"
                } else if index == 0 {
                    "⎧"
                } else if index + 1 == result.equations.len() {
                    "⎩"
                } else {
                    "⎪"
                };
                let variable = if result.canonical_rhs_scale == 1.0 {
                    "X"
                } else {
                    "Y"
                };
                let values = equation.coefficients.iter().copied()
                    .map(Some)
                    .chain(std::iter::once(None));
                let mut terms = String::new();
                for (column, coefficient) in values.enumerate() {
                    let value = coefficient.unwrap_or(equation.free_term);
                    if column > 0 {
                        terms.push_str(if value < 0.0 { " − " } else { " + " });
                    } else if value < 0.0 {
                        terms.push('−');
                    }
                    terms.push_str(&fmt(value.abs()));
                    if coefficient.is_some() {
                        terms.push_str(&format!("·{variable}{}", subscript(column + 1)));
                    }
                }
                let mut append_term = |value: f64, symbol: &str| {
                    if value != 0.0 {
                        terms.push_str(if value < 0.0 { " − " } else { " + " });
                        terms.push_str(&format!("{}·{symbol}", fmt(value.abs())));
                    }
                };
                if result.symbolic_ei {
                    append_term(result.raw_thermal_terms[index]
                        + result.raw_kinematic_terms[index], &result.symbolic_ei_base);
                    append_term(result.raw_symbolic_thermal_terms[index],
                        &format!("α₀{}", result.symbolic_ei_base));
                } else {
                    append_term(result.raw_symbolic_thermal_terms[index], "α₀");
                }
                rows.push(format!("{brace}  {terms} = 0"));
            }
            let mut text = String::from("Численная система уравнений:");
            if result.canonical_rhs_scale != 1.0 {
                text.push_str(&format!(" Yj = {}·Xj", fmt(result.canonical_rhs_scale)));
            }
            text.push('\n');
            text.push_str(&rows.join("\n"));
            text
        }
        1 => {
            let mut text = String::from("EI, принятые в методе сил:\n");
            for (index, rod) in document.data.model.rods.iter().enumerate() {
                if result.cut_members.contains(&index) {
                    continue;
                }
                if let Ok((ei, numeric)) = force_method::effective_ei(
                    &document.data.model, &document.data.fem, index,
                ) {
                    let source = if rod.stiffness_preset_id.is_some() {
                        "набор E/A/I"
                    } else if rod.rigidity_preset_id.is_some() {
                        let preset = document.data.model.rigidity_value(
                            rod, crate::Rigidity::Symbolic,
                        ).ok();
                        if preset.is_some_and(|value| value.numeric) { "численный набор EI" }
                        else if document.data.fem.members[index].ei > 0.0 {
                            "коэффициент набора × базовое EI"
                        } else { "аналитический набор EI" }
                    } else if document.data.fem.members[index].ei > 0.0 {
                        "EI МКЭ"
                    } else {
                        "коэффициент стержня"
                    };
                    let symbol = if numeric { "" } else if let Some(id) = rod.stiffness_preset_id {
                        if document.data.model.stiffness_presets.iter().any(|preset| preset.id == id && preset.all_analytical) { "·E₀I₀" } else { "·E₀" }
                    } else { "·EI₀" };
                    text.push_str(&format!("{}: {}{} ({})\n", rod.id, fmt(ei), symbol, source));
                }
            }
            text.push('\n');
            for (index, equation) in result.equations.iter().enumerate() {
                text.push_str(&format!("Уравнение {}: Σδ{}j·Xj + Δ{}P + Δ{}t + Δ{}c = 0\n",
                    index + 1, index + 1, index + 1, index + 1, index + 1));
                text.push_str(&format!("  Δ{}P = {}, Δ{}t = {}, Δ{}c = {}",
                    index + 1, fmt(result.raw_force_terms[index]),
                    index + 1, fmt(result.raw_thermal_terms[index]),
                    index + 1, fmt(result.raw_kinematic_terms[index])));
                if result.raw_symbolic_thermal_terms[index] != 0.0 {
                    text.push_str(&format!(", Δ{}t,α = {}·α₀",
                        index + 1, fmt(result.raw_symbolic_thermal_terms[index])));
                }
                text.push('\n');
                text.push_str(&format!("  X{} = {}", index + 1,
                    fmt(equation.result)));
                if result.stiffness_redundants[index] != 0.0 {
                    text.push_str(&format!(" + ({})·{}",
                        fmt(result.stiffness_redundants[index]),
                        result.symbolic_ei_base));
                }
                if result.symbolic_redundants[index] != 0.0 {
                    text.push_str(&format!(" + ({})·α₀{}",
                        fmt(result.symbolic_redundants[index]),
                        result.symbolic_ei_base));
                }
                text.push('\n');
            }
            text
        }
        2 => {
            let mut text = String::new();
            for (index, action) in result.actions.iter().enumerate() {
                text.push_str(&format!("X{} = {}\n", index + 1, action.label));
            }
            let model = &document.data.model;
            let active_rods = model.rods.iter().enumerate()
                .filter(|(index, _)| !result.cut_members.contains(index))
                .collect::<Vec<_>>();
            let symbolic_ei = active_rods.iter().all(|(index, _)| {
                force_method::effective_ei(model, &document.data.fem, *index)
                    .is_ok_and(|(_, numeric)| !numeric)
            });
            let (bending_label, axial_label) = if symbolic_ei {
                let base = if active_rods.iter().all(|(_, rod)| {
                    rod.stiffness_preset_id.is_some_and(|id| {
                        model.stiffness_presets.iter().any(|preset| preset.id == id && preset.all_analytical)
                    })
                }) {
                    "E₀I₀"
                } else if active_rods.iter().all(|(_, rod)| rod.stiffness_preset_id.is_some()) {
                    "E₀"
                } else {
                    "EI₀"
                };
                text.push_str(&format!("Вклады указаны как коэффициенты при общем множителе 1/{base}.\n\n"));
                (match base { "E₀I₀" => "M·m: коэф. при 1/(E₀I₀)", "E₀" => "M·m: коэф. при 1/E₀", _ => "M·m: коэф. при 1/EI₀" }, "N·n/EA")
            } else if result.educational_rounding && result.flexibility_scale != 1.0 {
                text.push_str(&format!(
                    "Все вклады и уравнения умножены на EI_ref = {} перед округлением.\n\n",
                    fmt(result.flexibility_scale)
                ));
                ("EI_ref·M·m/EI", "EI_ref·N·n/EA")
            } else {
                text.push('\n');
                ("M·m/EI", "N·n/EA")
            };
            for (row, entries) in result.terms.iter().enumerate() {
                for (column, terms) in entries.iter().enumerate() {
                    if column == result.actions.len() && !result.included_force { continue; }
                    text.push_str(&format!("{}:\n", if column == result.actions.len() {
                        format!("Δ{}P", row + 1)
                    } else { format!("δ{}{}", row + 1, column + 1) }));
                    for term in terms {
                        for part in &term.parts {
                            text.push_str(&format!(
                                "  {}: x = {}…{}; {} = {}, {} = {}, вклад = {}\n",
                                term.rod_id,
                                fmt(part.start),
                                fmt(part.end),
                                bending_label,
                                fmt(part.bending),
                                axial_label,
                                fmt(part.axial),
                                fmt(part.total)
                            ));
                        }
                        text.push_str(&format!("  {}: {} = {}, {} = {}, вклад = {}\n",
                            term.rod_id, bending_label, fmt(term.bending), axial_label,
                            fmt(term.axial), fmt(term.total)));
                    }
                    text.push_str(&format!("  Сумма = {}\n\n", fmt(if column == result.actions.len() {
                        result.equations[row].free_term
                    } else { result.equations[row].coefficients[column] })));
                }
            }
            text
        }
        4 => {
            if !result.included_thermal { return "Температурное воздействие не выбрано".into(); }
            let mut text = String::from("Температурные свободные члены: Δᵢt = Σα[(Δt/h)·ΩMᵢ + t₀·ΩNᵢ]. Для удалённого двухшарнирного стержня вместо ΩNᵢ берётся его длина L: Δt = αt₀L.\n");
            for (index, row) in result.thermal_terms.iter().enumerate() {
                text.push_str(&format!("\nΔ{}t:\n", index + 1));
                for term in row {
                    if term.removed_member {
                        text.push_str(&format!("{}: удалённый двухшарнирный стержень, свободное удлинение αt₀L.\n", term.rod_id));
                    }
                    text.push_str(&format!(
                        "{}: t₁={}, t₂={}, h={}; ΩM={}, ΩN={}; изгиб={}, ось={}; вклад={}{}\n",
                        term.rod_id, fmt(term.upper_or_left),
                        fmt(term.lower_or_right), fmt(term.section_height),
                        fmt(term.moment_area), fmt(term.normal_area),
                        fmt(term.bending), fmt(term.axial),
                        fmt(term.contribution),
                        if term.symbolic_alpha { "·α₀" } else { "" }));
                    if result.educational_rounding {
                        let scale = result.flexibility_scale * if term.symbolic_alpha {
                            result.symbolic_rhs_scale
                        } else { result.thermal_rhs_scale };
                        text.push_str(&format!("  Учебная запись вклада после умножения на {}: {}{}\n",
                            fmt(scale),
                            fmt((term.contribution * scale * 100.0).round() / 100.0),
                            if term.symbolic_alpha { "·α₀" } else { "" }));
                    }
                }
                text.push_str(&format!("Сумма: {} + {}·α₀\n",
                    fmt(result.raw_thermal_terms[index]),
                    fmt(result.raw_symbolic_thermal_terms[index])));
                if result.educational_rounding {
                    text.push_str(&format!("Суммы учебных записей отдельных температурных систем: {} + {}·α₀\n",
                        fmt(result.recorded_thermal_terms[index]),
                        fmt(result.recorded_symbolic_thermal_terms[index])));
                }
            }
            if result.educational_rounding && result.thermal_rhs_scale != 1.0 {
                text.push_str(&format!("\nПри решении численный температурный свободный член и соответствующее неизвестное масштабированы в {} раз до округления.\n",
                    fmt(result.thermal_rhs_scale)));
            }
            text
        }
        5 => {
            if !result.included_kinematic { return "Кинематическое воздействие не выбрано".into(); }
            let mut text = String::from("Кинематические свободные члены: Δᵢc = −ΣR̄ᵢₖcₖ. Реакции снятых связей восстановлены по заменяющим единичным действиям.\n");
            for (index, row) in result.kinematic_terms.iter().enumerate() {
                text.push_str(&format!("\nΔ{}c:\n", index + 1));
                for term in row {
                    text.push_str(&format!("{} ({}): c={}, R̄={}, вклад={}\n",
                        term.node_id, term.direction.symbol(),
                        fmt(term.displacement),
                        fmt(term.unit_reaction),
                        fmt(term.contribution)));
                    if result.educational_rounding {
                        let scale = result.flexibility_scale * result.kinematic_rhs_scale;
                        text.push_str(&format!("  Учебная запись вклада после умножения на {}: {}\n",
                            fmt(scale),
                            fmt((term.contribution * scale * 100.0).round() / 100.0)));
                    }
                }
                text.push_str(&format!("Сумма: {}\n",
                    fmt(result.raw_kinematic_terms[index])));
                if result.educational_rounding {
                    text.push_str(&format!("Сумма учебных записей отдельной кинематической системы: {}\n",
                        fmt(result.recorded_kinematic_terms[index])));
                }
            }
            if result.educational_rounding && result.kinematic_rhs_scale != 1.0 {
                text.push_str(&format!("\nПри решении кинематический свободный член и соответствующее неизвестное масштабированы в {} раз до округления.\n",
                    fmt(result.kinematic_rhs_scale)));
            }
            text
        }
        3 => {
            let mut text = format!("Проверка совместности всех выбранных вкладов: max |ΣδᵢⱼXⱼ + Δᵢ| = {}\nПроверка взаимности: max |δᵢⱼ − δⱼᵢ| = {}\nГлобальное равновесие численной части: ΣFx = {}, ΣFy = {}, ΣMz = {}\n",
                fmt(result.checks.compatibility_error), fmt(result.checks.reciprocity_error),
                fmt(result.checks.force_balance_x), fmt(result.checks.force_balance_y),
                fmt(result.checks.moment_balance));
            if let Some([fx, fy, mz]) = result.checks.stiffness_balance {
                text.push_str(&format!("Равновесие коэффициента при {}: ΣFx = {}, ΣFy = {}, ΣMz = {}\n",
                    result.symbolic_ei_base, fmt(fx), fmt(fy), fmt(mz)));
            }
            if let Some([fx, fy, mz]) = result.checks.symbolic_balance {
                text.push_str(&format!("Равновесие коэффициента при α₀{}: ΣFx = {}, ΣFy = {}, ΣMz = {}\n",
                    result.symbolic_ei_base, fmt(fx), fmt(fy), fmt(mz)));
            }
            if let Some(symmetry) = &result.symmetry { text.push_str(&format!("{}\n", symmetry.description)); }
            text
        }
        _ => format!("Степень статической неопределимости: {}. Основная система устойчива и статически определима.\nЗаменяющие усилия: {}\nУчебный расчёт: {}. Проверка симметрии: {}.\n",
            result.original_redundancy,
            result.actions.iter().enumerate()
                .map(|(index, action)| format!("X{} = {}", index + 1, action.label))
                .collect::<Vec<_>>().join(", "),
            if result.educational_rounding { "включён" } else { "выключен" },
            if result.symmetry.is_some() { "выполнена" } else { "не запрошена" }),
    }
}

fn document_solve_floor(document: &mut Document) -> Result<(), String> {
    document.data.fem.reconcile(&document.data.model);
    document.floor_result = Some(FloorScheme::calculate(
        &document.data.model,
        &document.data.fem,
    )?);
    Ok(())
}

fn document_floor_segments(document: &Document) -> Vec<ffi::FloorSegmentDto> {
    document
        .floor_result
        .as_ref()
        .map(|floor| {
            floor
                .segments
                .iter()
                .map(|segment| ffi::FloorSegmentDto {
                    first_node: segment.first_node as u32,
                    last_node: segment.last_node as u32,
                    first_rod: segment.first_rod as u32,
                    last_rod: segment.last_rod as u32,
                    ground_rank: segment.ground_rank as u8,
                    bending_rank: segment.bending_rank as u8,
                    stage: segment.stage as u8,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn document_floor_hinges(document: &Document) -> Vec<ffi::FloorHingeDto> {
    document
        .floor_result
        .as_ref()
        .map(|floor| {
            floor
                .hinges
                .iter()
                .enumerate()
                .map(|(index, &node)| ffi::FloorHingeDto {
                    node_index: node as u32,
                    fx: floor.hinge_forces[index][0],
                    fy: floor.hinge_forces[index][1],
                })
                .collect()
        })
        .unwrap_or_default()
}

fn document_floor_reactions(document: &Document) -> Vec<ffi::ReactionDto> {
    document
        .floor_result
        .as_ref()
        .map(|floor| {
            floor
                .reactions
                .iter()
                .enumerate()
                .map(|(index, reaction)| ffi::ReactionDto {
                    node_index: index as u32,
                    x: reaction[0],
                    y: reaction[1],
                    mz: reaction[2],
                })
                .collect()
        })
        .unwrap_or_default()
}

fn document_floor_curve(document: &Document, field: u8) -> Vec<ffi::CurvePointDto> {
    let Some(floor) = &document.floor_result else {
        return Vec::new();
    };
    floor
        .member_sections
        .iter()
        .enumerate()
        .flat_map(|(rod, sections)| {
            let reversed = document.data.model.rods[rod].start_node
                != floor.nodes[floor.rods.iter().position(|&id| id == rod).unwrap_or(0)];
            let ordered: Vec<_> = if reversed {
                sections.iter().rev().collect()
            } else {
                sections.iter().collect()
            };
            ordered
                .into_iter()
                .map(move |(t, section)| ffi::CurvePointDto {
                    rod_index: rod as u32,
                    t: if reversed { 1.0 - t } else { *t },
                    value: match field {
                        1 => section.q,
                        _ => section.m,
                    },
                })
        })
        .collect()
}

fn document_floor_ordinate(
    document: &Document,
    field: u8,
    rod: u32,
    t: f64,
) -> Result<f64, String> {
    if !t.is_finite() || !(0.0..=1.0).contains(&t) {
        return Err("сечение вне стержня".into());
    }
    let floor = document
        .floor_result
        .as_ref()
        .ok_or("сначала рассчитайте поэтажную схему")?;
    let order = floor
        .rods
        .iter()
        .position(|&id| id == rod as usize)
        .ok_or("стержень не найден")?;
    let reverse = document.data.model.rods[rod as usize].start_node != floor.nodes[order];
    let section = floor
        .section(rod as usize, if reverse { 1.0 - t } else { t })
        .ok_or("сечение не найдено")?;
    Ok(if field == 1 { section.q } else { section.m })
}

fn document_floor_details(document: &Document, from_right: bool) -> String {
    let Some(floor) = &document.floor_result else {
        return "Нажмите «Построить и рассчитать». Поэтажная схема доступна для горизонтальной балки с внутренними шарнирами.".into();
    };
    let model = &document.data.model;
    let mut text = format!(
        "Поэтажная схема: {} участков, {} внутренних шарниров.\nПроверены число и независимость связей всей балки.\n",
        floor.segments.len(), floor.hinges.len()
    );
    let mut order: Vec<_> = (0..floor.segments.len()).collect();
    order.sort_by(|&a, &b| {
        floor.segments[a]
            .stage
            .cmp(&floor.segments[b].stage)
            .then_with(|| {
                let xa = model.nodes[floor.segments[a].first_node].position.x;
                let xb = model.nodes[floor.segments[b].first_node].position.x;
                if from_right {
                    xb.total_cmp(&xa)
                } else {
                    xa.total_cmp(&xb)
                }
            })
    });
    for (displayed, index) in order.into_iter().enumerate() {
        let segment = &floor.segments[index];
        text.push_str(&format!(
            "\nЭтаж {}, участок {}: {}—{}, связи с основанием: ранг {}, изгибный ранг {}. {}\n",
            displayed + 1,
            displayed + 1,
            model.nodes[segment.first_node].id,
            model.nodes[segment.last_node].id,
            segment.ground_rank,
            segment.bending_rank,
            if segment.bending_rank == 0 {
                "Подвешенный участок: рассчитывается первым."
            } else {
                "Несущий участок: принимает силы от соседних шарниров."
            }
        ));
        for &rod in &floor.rods[segment.first_rod..=segment.last_rod] {
            let sections = &floor.member_sections[rod];
            if let (Some((_, start)), Some((_, end))) = (sections.first(), sections.last()) {
                let position = floor.rods.iter().position(|&id| id == rod).unwrap_or(0);
                let x0 = model.nodes[floor.nodes[position]].position.x;
                let x1 = model.nodes[floor.nodes[position + 1]].position.x;
                let length = x1 - x0;
                let member = &document.data.fem.members[rod];
                let middle = floor.section(rod, 0.5).unwrap_or(*start);
                let mut q = format!(
                    "Q(x) = {} + ({})·x",
                    crate::format_number(start.q),
                    crate::format_number(member.qy)
                );
                let mut m = format!(
                    "M(x) = {} + ({})·x + ({})·x²/2",
                    crate::format_number(start.m),
                    crate::format_number(start.q),
                    crate::format_number(member.qy)
                );
                let forward = model.rods[rod].start_node == floor.nodes[position];
                for load in &member.point_loads {
                    let at = if forward { load.xi } else { 1.0 - load.xi } * length;
                    q.push_str(&format!(
                        " + ({})·H(x−{})",
                        crate::format_number(load.fy),
                        crate::format_number(at)
                    ));
                    m.push_str(&format!(
                        " + [({})·(x−{}) − ({})]·H(x−{})",
                        crate::format_number(load.fy),
                        crate::format_number(at),
                        crate::format_number(load.mz),
                        crate::format_number(at)
                    ));
                }
                text.push_str(&format!(
                    "  Стержень {}, x слева направо, 0 ≤ x ≤ {}\n  {q}\n  {m}\n  Сечения: M(0)={}, M(L/2)={}, M(L)={}; Q(0)={}, Q(L/2)={}, Q(L)={}\n",
                    model.rods[rod].id,
                    crate::format_number(length),
                    crate::format_number(start.m),
                    crate::format_number(middle.m),
                    crate::format_number(end.m),
                    crate::format_number(start.q),
                    crate::format_number(middle.q),
                    crate::format_number(end.q)
                ));
            }
        }
    }
    text.push_str("\nСилы в шарнирах (на левый участок; на правый — противоположные):\n");
    for (index, &node) in floor.hinges.iter().enumerate() {
        text.push_str(&format!(
            "  {}: H={}, V={}\n",
            model.nodes[node].id,
            crate::format_number(floor.hinge_forces[index][0]),
            crate::format_number(floor.hinge_forces[index][1])
        ));
    }
    text.push_str("\nОпорные реакции исходной балки:\n");
    for (index, reaction) in floor.reactions.iter().enumerate() {
        if reaction.iter().any(|value| value.abs() > 1e-9) {
            text.push_str(&format!(
                "  {}: Rx={}, Ry={}, Mz={}\n",
                model.nodes[index].id,
                crate::format_number(reaction[0]),
                crate::format_number(reaction[1]),
                crate::format_number(reaction[2])
            ));
        }
    }
    text
}

fn document_results(document: &Document) -> Result<Vec<ffi::ResultLineDto>, String> {
    let decimals = document
        .data
        .calculation_rounding
        .then_some(document.data.calculation_decimals);
    let force = calculate_displacement_components_with_rounding(
        &document.data.model,
        document.data.rigidity,
        decimals,
    )?;
    let thermal = calculate_thermal_displacement_components_with_rounding(
        &document.data.model,
        document.data.thermal_expansion,
        decimals,
    )?;
    let kinematic =
        calculate_kinematic_displacement_components_with_rounding(&document.data.model, Some(5))?;
    let mut lines = Vec::new();
    let selected_units = [
        document.data.fem.units.x,
        document.data.fem.units.y,
        document.data.fem.units.rotation,
    ];
    for (component, (f, t, k)) in [
        (force.horizontal, thermal.horizontal, kinematic.horizontal),
        (force.vertical, thermal.vertical, kinematic.vertical),
        (force.rotation, thermal.rotation, kinematic.rotation),
    ]
    .into_iter()
    .enumerate()
    {
        if !selected_units[component] {
            continue;
        }
        lines.push(ffi::ResultLineDto {
            effect: 0,
            component: component as u8,
            value: f.formatted_displacement(),
            details: f
                .contributions
                .iter()
                .map(|item| {
                    format!(
                        "{}: ∫M·m ds = {}, вклад = {}",
                        item.segment_id,
                        crate::format_number(item.raw_integral),
                        crate::format_number(item.integral)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        });
        lines.push(ffi::ResultLineDto {
            effect: 1,
            component: component as u8,
            value: t.formatted_displacement(),
            details: t
                .contributions
                .iter()
                .map(|item| {
                    format!(
                        "{}: изгиб = {}, осевая часть = {}",
                        item.rod_id,
                        crate::format_number(item.bending_term),
                        crate::format_number(item.axial_term)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        });
        lines.push(ffi::ResultLineDto {
            effect: 2,
            component: component as u8,
            value: format!("{:.5}", k.total),
            details: k
                .contributions
                .iter()
                .map(|item| {
                    format!(
                        "{} {}: −({})·({}) = {:.5}",
                        item.node_id,
                        item.direction.symbol(),
                        crate::format_number(item.unit_reaction),
                        crate::format_number(item.displacement),
                        item.value
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        });
    }
    Ok(lines)
}

fn changed(document: &mut Document) {
    document.revision += 1;
    document.fem_result = None;
    document.force_method_result = None;
    document.floor_result = None;
}

fn validate_draft(model: &StructuralModel) -> Result<(), String> {
    model.validate_unique_geometry()?;
    model.validate_hinges()?;
    Ok(())
}

fn document_add_node(document: &mut Document, id: &str, x: f64, y: f64) -> Result<(), String> {
    let old = document.data.model.clone();
    let id = if id.trim().is_empty() {
        next_node_id(&old.nodes)
    } else {
        id.trim().to_string()
    };
    document.data.model.nodes.push(Node {
        id,
        position: Point { x, y },
    });
    if let Err(error) = validate_draft(&document.data.model) {
        document.data.model = old;
        return Err(error);
    }
    document.data.fem.reconcile(&document.data.model);
    changed(document);
    Ok(())
}

fn document_set_node(
    document: &mut Document,
    index: u32,
    id: &str,
    x: f64,
    y: f64,
) -> Result<(), String> {
    let old = document.data.model.clone();
    let node = document
        .data
        .model
        .nodes
        .get_mut(index as usize)
        .ok_or("точка не найдена")?;
    node.id = id.trim().into();
    node.position = Point { x, y };
    if let Err(error) = validate_draft(&document.data.model) {
        document.data.model = old;
        return Err(error);
    }
    document.data.fem.reconcile(&document.data.model);
    changed(document);
    Ok(())
}

fn document_remove_node(document: &mut Document, index: u32) -> Result<(), String> {
    let index = index as usize;
    if index >= document.data.model.nodes.len() {
        return Err("точка не найдена".into());
    }
    document
        .data
        .model
        .rods
        .retain(|rod| rod.start_node != index && rod.end_node != index);
    for rod in &mut document.data.model.rods {
        if rod.start_node > index {
            rod.start_node -= 1;
        }
        if rod.end_node > index {
            rod.end_node -= 1;
        }
    }
    document
        .data
        .model
        .supports
        .retain(|support| support.node != index);
    for support in &mut document.data.model.supports {
        if support.node > index {
            support.node -= 1;
        }
    }
    document.data.model.nodes.remove(index);
    document.data.model.target_node = document
        .data
        .model
        .target_node
        .min(document.data.model.nodes.len().saturating_sub(1));
    document.data.fem.reconcile(&document.data.model);
    changed(document);
    Ok(())
}

fn document_add_rod(document: &mut Document, id: &str, start: u32, end: u32) -> Result<(), String> {
    let start = start as usize;
    let end = end as usize;
    if start >= document.data.model.nodes.len() || end >= document.data.model.nodes.len() {
        return Err("точка стержня не найдена".into());
    }
    let id = if id.trim().is_empty() {
        crate::rod_id_from_nodes(&document.data.model.nodes, start, end).unwrap_or_default()
    } else {
        id.trim().into()
    };
    document.data.model.rods.push(Rod::blank(id, start, end));
    if let Err(error) = validate_draft(&document.data.model) {
        document.data.model.rods.pop();
        return Err(error);
    }
    document.data.fem.reconcile(&document.data.model);
    changed(document);
    Ok(())
}

fn document_set_rod(
    document: &mut Document,
    index: u32,
    id: &str,
    start: u32,
    end: u32,
    h: f64,
    hinge_start: bool,
    hinge_end: bool,
    ei_preset: i32,
    alpha_preset: i32,
) -> Result<(), String> {
    let old = document.data.model.clone();
    let mut rod = old
        .rods
        .get(index as usize)
        .cloned()
        .ok_or("стержень не найден")?;
    let swapped = rod.start_node == end as usize && rod.end_node == start as usize;
    let unchanged_hinges =
        hinge_start == rod.release_start_moment && hinge_end == rod.release_end_moment;
    if swapped {
        reverse_rod_diagrams(&mut rod)?;
    }
    rod.id = id.trim().into();
    rod.start_node = start as usize;
    rod.end_node = end as usize;
    rod.section_height = h;
    rod.release_start_moment = if swapped && unchanged_hinges {
        hinge_end
    } else {
        hinge_start
    };
    rod.release_end_moment = if swapped && unchanged_hinges {
        hinge_start
    } else {
        hinge_end
    };
    rod.rigidity_preset_id = (ei_preset >= 0).then_some(ei_preset as u32);
    rod.thermal_preset_id = (alpha_preset >= 0).then_some(alpha_preset as u32);
    document.data.model.rods[index as usize] = rod;
    if let Err(error) = document.data.model.validate() {
        document.data.model = old;
        return Err(error);
    }
    document.data.fem.reconcile(&document.data.model);
    changed(document);
    Ok(())
}

fn reverse_rod_diagrams(rod: &mut Rod) -> Result<(), String> {
    rod.load_diagram = rod.load_diagram.reversed_with_sign(true)?;
    rod.unit_x_diagram = rod.unit_x_diagram.reversed_with_sign(true)?;
    rod.unit_y_diagram = rod.unit_y_diagram.reversed_with_sign(true)?;
    rod.unit_rotation_diagram = rod.unit_rotation_diagram.reversed_with_sign(true)?;
    rod.normal_diagram = rod.normal_diagram.reversed_with_sign(false)?;
    rod.shear_diagram = rod.shear_diagram.reversed_with_sign(false)?;
    rod.unit_normal_x_diagram = rod.unit_normal_x_diagram.reversed_with_sign(false)?;
    rod.unit_normal_y_diagram = rod.unit_normal_y_diagram.reversed_with_sign(false)?;
    rod.unit_normal_rotation_diagram =
        rod.unit_normal_rotation_diagram.reversed_with_sign(false)?;
    Ok(())
}

fn document_set_local_axis_inverted(
    document: &mut Document,
    index: u32,
    inverted: bool,
) -> Result<(), String> {
    let rod = document
        .data
        .model
        .rods
        .get_mut(index as usize)
        .ok_or("стержень не найден")?;
    if rod.local_axis_inverted != inverted {
        rod.local_axis_inverted = inverted;
        changed(document);
    }
    Ok(())
}

fn document_set_local_axis_mode(document: &mut Document, mode: u8) -> Result<(), String> {
    let mode = match mode {
        0 => LocalAxisMode::EndpointOrder,
        1 => LocalAxisMode::RightOrUp,
        _ => return Err("неизвестный режим местных осей".into()),
    };
    if document.data.model.local_axis_mode != mode {
        document.data.model.local_axis_mode = mode;
        changed(document);
    }
    Ok(())
}

fn document_remove_rod(document: &mut Document, index: u32) -> Result<(), String> {
    let index = index as usize;
    if index >= document.data.model.rods.len() {
        return Err("стержень не найден".into());
    }
    document.data.model.rods.remove(index);
    document.data.fem.reconcile(&document.data.model);
    changed(document);
    Ok(())
}

fn generated_ei_preset(model: &StructuralModel, rod: &Rod, previous_ei: f64) -> bool {
    rod.rigidity_preset_id.is_some_and(|id| {
        model.rigidity_presets.iter().any(|preset| {
            preset.id == id
                && preset.name.starts_with("EI МКЭ ")
                && preset.value.numeric
                && preset
                    .value
                    .numeric_value()
                    .is_some_and(|value| (value - previous_ei).abs() <= 1e-9 * previous_ei.max(1.0))
        })
    })
}

/// Применяет обе таблицы за одну операцию. Сохранённые инженерные свойства
/// строк и нагрузки МКЭ остаются привязаны к своим строкам.
fn document_replace_geometry(
    document: &mut Document,
    nodes: Vec<ffi::GeometryNodeDto>,
    rods: Vec<ffi::GeometryRodDto>,
    point_loads: Vec<ffi::GeometryPointLoadDto>,
) -> Result<(), String> {
    if nodes.is_empty() && !rods.is_empty() {
        return Err("для стержней сначала задайте точки".into());
    }
    if let Some((index, _)) = rods
        .iter()
        .enumerate()
        .find(|(_, rod)| rod.start as usize >= nodes.len() || rod.end as usize >= nodes.len())
    {
        return Err(format!(
            "стержень в строке {} ссылается на отсутствующую точку",
            index + 1
        ));
    }
    for (index, node) in nodes.iter().enumerate() {
        support_from_code(node.support)?;
        if ![node.normal_deg, node.fx, node.fy, node.mz]
            .iter()
            .all(|value| value.is_finite())
        {
            return Err(format!(
                "точка в строке {}: некорректная опора или нагрузка",
                index + 1
            ));
        }
    }
    for (index, rod) in rods.iter().enumerate() {
        if ![rod.qx, rod.qy, rod.ea, rod.ei, rod.t_upper, rod.t_lower]
            .iter()
            .all(|value| value.is_finite())
            || rod.ea < 0.0
            || rod.ei < 0.0
        {
            return Err(format!(
                "стержень в строке {}: некорректная нагрузка или жёсткость",
                index + 1
            ));
        }
    }
    for (index, load) in point_loads.iter().enumerate() {
        if load.rod as usize >= rods.len()
            || !load.xi.is_finite()
            || !(0.0..=1.0).contains(&load.xi)
            || ![load.fx, load.fy, load.mz]
                .iter()
                .all(|value| value.is_finite())
        {
            return Err(format!(
                "сосредоточенная нагрузка в строке {} некорректна",
                index + 1
            ));
        }
    }
    let old = &document.data.model;
    let old_fem = &document.data.fem;
    let node_sources = nodes
        .iter()
        .map(|node| (node.source_index >= 0).then_some(node.source_index as usize))
        .collect::<Vec<_>>();
    let rod_sources = rods
        .iter()
        .map(|rod| (rod.source_index >= 0).then_some(rod.source_index as usize))
        .collect::<Vec<_>>();
    for (sources, length, kind) in [
        (&node_sources, old.nodes.len(), "точки"),
        (&rod_sources, old.rods.len(), "стержня"),
    ] {
        let mut used = vec![false; length];
        for &source in sources.iter().flatten() {
            if source >= length || std::mem::replace(&mut used[source], true) {
                return Err(format!("некорректный исходный индекс {kind}"));
            }
        }
    }
    let mut node_index_map = vec![None; old.nodes.len()];
    for (new_index, source) in node_sources.iter().enumerate() {
        if let Some(source) = source {
            node_index_map[*source] = Some(new_index);
        }
    }
    let mut model = old.clone();
    model.nodes = nodes
        .iter()
        .map(|node| Node {
            id: node.id.trim().into(),
            position: Point {
                x: node.x,
                y: node.y,
            },
        })
        .collect();
    model.rods = rods
        .iter()
        .enumerate()
        .map(|(index, item)| -> Result<Rod, String> {
            let source = rod_sources[index];
            let mut rod = source
                .and_then(|source| old.rods.get(source))
                .cloned()
                .unwrap_or_else(|| {
                    Rod::blank(String::new(), item.start as usize, item.end as usize)
                });
            if source.is_some()
                && node_sources[item.start as usize] == Some(rod.end_node)
                && node_sources[item.end as usize] == Some(rod.start_node)
            {
                reverse_rod_diagrams(&mut rod)?;
            }
            rod.id = item.id.trim().into();
            rod.start_node = item.start as usize;
            rod.end_node = item.end as usize;
            rod.section_height = item.h;
            rod.release_start_moment = item.hinge_start;
            rod.release_end_moment = item.hinge_end;
            rod.temperature = item.has_temperature.then_some(TemperatureLoad {
                upper_or_left: item.t_upper,
                lower_or_right: item.t_lower,
            });
            if source.is_none() {
                rod.rigidity_preset_id = model
                    .rigidity_presets
                    .first()
                    .filter(|value| !value.name.starts_with("EI МКЭ "))
                    .map(|value| value.id);
                rod.thermal_preset_id = model.thermal_presets.first().map(|value| value.id);
            }
            let previous_ei = source
                .and_then(|source| old_fem.members.get(source))
                .map_or(0.0, |member| member.ei);
            if (previous_ei - item.ei).abs() > 1e-12 && generated_ei_preset(old, &rod, previous_ei)
            {
                rod.rigidity_preset_id = None;
            }
            Ok(rod)
        })
        .collect::<Result<Vec<_>, _>>()?;
    model.supports = old
        .supports
        .iter()
        .filter_map(|support| {
            node_index_map
                .get(support.node)
                .copied()
                .flatten()
                .map(|new_index| {
                    let mut preserved = support.clone();
                    preserved.node = new_index;
                    preserved
                })
        })
        .collect();
    if model.nodes.is_empty() {
        model.target_node = 0;
    } else {
        model.target_node = node_index_map
            .get(old.target_node)
            .copied()
            .flatten()
            .unwrap_or(old.target_node.min(model.nodes.len() - 1));
    }
    validate_draft(&model)?;
    let mut fem = old_fem.clone();
    fem.nodes = model
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            let mut item = node_sources[index]
                .and_then(|source| old_fem.nodes.get(source))
                .cloned()
                .unwrap_or_else(|| FemNode {
                    id: node.id.clone(),
                    support: SupportKind::Free,
                    normal_deg: 90.0,
                    fx: 0.0,
                    fy: 0.0,
                    mz: 0.0,
                });
            item.id = node.id.clone();
            item.support = support_from_code(nodes[index].support).unwrap();
            item.normal_deg = nodes[index].normal_deg;
            item.fx = nodes[index].fx;
            item.fy = nodes[index].fy;
            item.mz = nodes[index].mz;
            item
        })
        .collect();
    fem.members = model
        .rods
        .iter()
        .enumerate()
        .map(|(index, rod)| {
            let start = &model.nodes[rod.start_node].id;
            let end = &model.nodes[rod.end_node].id;
            let source = rod_sources[index];
            let mut item = source
                .and_then(|source| old_fem.members.get(source))
                .cloned()
                .unwrap_or_else(|| FemMember {
                    id: rod.id.clone(),
                    start_id: start.clone(),
                    end_id: end.clone(),
                    ea: 0.0,
                    ei: 0.0,
                    qx: 0.0,
                    qy: 0.0,
                    point_loads: Vec::new(),
                });
            if source
                .and_then(|source| old.rods.get(source))
                .is_some_and(|previous| {
                    node_sources[rod.start_node] == Some(previous.end_node)
                        && node_sources[rod.end_node] == Some(previous.start_node)
                })
            {
                for load in &mut item.point_loads {
                    load.xi = 1.0 - load.xi;
                }
            }
            item.id = rod.id.clone();
            item.start_id = start.clone();
            item.end_id = end.clone();
            item.qx = rods[index].qx;
            item.qy = rods[index].qy;
            item.ea = rods[index].ea;
            item.ei = rods[index].ei;
            item.point_loads.clear();
            Ok(item)
        })
        .collect::<Result<Vec<_>, String>>()?;
    for load in point_loads {
        fem.members[load.rod as usize].point_loads.push(PointLoad {
            xi: load.xi,
            fx: load.fx,
            fy: load.fy,
            mz: load.mz,
        });
    }
    fem.target_node_id = model
        .nodes
        .get(model.target_node)
        .map_or(String::new(), |node| node.id.clone());
    document.data.model = model;
    document.data.fem = fem;
    changed(document);
    Ok(())
}

fn document_set_target(document: &mut Document, index: u32) -> Result<(), String> {
    if index as usize >= document.data.model.nodes.len() {
        return Err("искомая точка не найдена".into());
    }
    document.data.model.target_node = index as usize;
    document.data.fem.target_node_id = document.data.model.nodes[index as usize].id.clone();
    changed(document);
    Ok(())
}

fn document_set_property(
    document: &mut Document,
    alpha: bool,
    id: u32,
    name: &str,
    numeric: bool,
    factor: f64,
    mantissa: f64,
    exponent: i32,
) -> Result<(), String> {
    let value = PropertyValue {
        numeric,
        symbolic_factor: factor,
        mantissa,
        exponent,
    };
    value.validate()?;
    if name.trim().is_empty() {
        return Err("название свойства пусто".into());
    }
    let model = &mut document.data.model;
    let presets = if alpha {
        &mut model.thermal_presets
    } else {
        &mut model.rigidity_presets
    };
    if presets
        .iter()
        .any(|item| item.id != id && item.name.eq_ignore_ascii_case(name.trim()))
    {
        return Err("название свойства повторяется".into());
    }
    if let Some(preset) = presets.iter_mut().find(|item| item.id == id) {
        preset.name = name.trim().into();
        preset.value = value;
    } else {
        presets.push(PropertyPreset {
            id,
            name: name.trim().into(),
            value,
        });
    }
    changed(document);
    Ok(())
}

fn document_remove_property(document: &mut Document, alpha: bool, id: u32) -> Result<(), String> {
    let model = &mut document.data.model;
    if model.rods.iter().any(|rod| {
        if alpha {
            rod.thermal_preset_id == Some(id)
        } else {
            rod.rigidity_preset_id == Some(id)
        }
    }) {
        return Err("свойство назначено стержню".into());
    }
    let presets = if alpha {
        &mut model.thermal_presets
    } else {
        &mut model.rigidity_presets
    };
    let before = presets.len();
    presets.retain(|item| item.id != id);
    if presets.len() == before {
        return Err("свойство не найдено".into());
    }
    changed(document);
    Ok(())
}

fn support_code(value: SupportKind) -> i32 {
    match value {
        SupportKind::Free => 0,
        SupportKind::Fixed => 1,
        SupportKind::Pin => 2,
        SupportKind::Roller => 3,
        SupportKind::Guided => 4,
    }
}

fn support_from_code(value: i32) -> Result<SupportKind, String> {
    match value {
        0 => Ok(SupportKind::Free),
        1 => Ok(SupportKind::Fixed),
        2 => Ok(SupportKind::Pin),
        3 => Ok(SupportKind::Roller),
        4 => Ok(SupportKind::Guided),
        _ => Err("неизвестный тип опоры".into()),
    }
}

fn document_set_fem_node(
    document: &mut Document,
    index: u32,
    support: i32,
    normal_deg: f64,
    fx: f64,
    fy: f64,
    mz: f64,
) -> Result<(), String> {
    if ![normal_deg, fx, fy, mz]
        .iter()
        .all(|value| value.is_finite())
    {
        return Err("параметры узла должны быть конечными числами".into());
    }
    document.data.fem.reconcile(&document.data.model);
    let node = document
        .data
        .fem
        .nodes
        .get_mut(index as usize)
        .ok_or("точка не найдена")?;
    node.support = support_from_code(support)?;
    node.normal_deg = normal_deg;
    node.fx = fx;
    node.fy = fy;
    node.mz = mz;
    changed(document);
    Ok(())
}

fn document_set_fem_rod(
    document: &mut Document,
    index: u32,
    qx: f64,
    qy: f64,
    ea: f64,
    ei: f64,
) -> Result<(), String> {
    if ![qx, qy, ea, ei].iter().all(|value| value.is_finite()) || ea < 0.0 || ei < 0.0 {
        return Err("нагрузки должны быть конечными, жёсткости неотрицательными".into());
    }
    document.data.fem.reconcile(&document.data.model);
    let previous_ei = document
        .data
        .fem
        .members
        .get(index as usize)
        .ok_or("стержень не найден")?
        .ei;
    if (previous_ei - ei).abs() > 1e-12 {
        let reset = document
            .data
            .model
            .rods
            .get(index as usize)
            .is_some_and(|rod| generated_ei_preset(&document.data.model, rod, previous_ei));
        if reset {
            document.data.model.rods[index as usize].rigidity_preset_id = None;
        }
    }
    let rod = document
        .data
        .fem
        .members
        .get_mut(index as usize)
        .ok_or("стержень не найден")?;
    rod.qx = qx;
    rod.qy = qy;
    rod.ea = ea;
    rod.ei = ei;
    changed(document);
    Ok(())
}

fn document_add_point_load(
    document: &mut Document,
    rod: u32,
    xi: f64,
    fx: f64,
    fy: f64,
    mz: f64,
) -> Result<(), String> {
    if !(0.0..=1.0).contains(&xi) || ![fx, fy, mz].iter().all(|value| value.is_finite()) {
        return Err("положение должно быть от 0 до 1, нагрузки конечными".into());
    }
    document.data.fem.reconcile(&document.data.model);
    let member = document
        .data
        .fem
        .members
        .get_mut(rod as usize)
        .ok_or("стержень не найден")?;
    member.point_loads.push(PointLoad { xi, fx, fy, mz });
    changed(document);
    Ok(())
}

fn document_remove_point_load(document: &mut Document, rod: u32, index: u32) -> Result<(), String> {
    let member = document
        .data
        .fem
        .members
        .get_mut(rod as usize)
        .ok_or("стержень не найден")?;
    if index as usize >= member.point_loads.len() {
        return Err("нагрузка не найдена".into());
    }
    member.point_loads.remove(index as usize);
    changed(document);
    Ok(())
}

fn document_set_temperature(
    document: &mut Document,
    rod: u32,
    active: bool,
    upper: f64,
    lower: f64,
) -> Result<(), String> {
    if !upper.is_finite() || !lower.is_finite() {
        return Err("температура некорректна".into());
    }
    let rod = document
        .data
        .model
        .rods
        .get_mut(rod as usize)
        .ok_or("стержень не найден")?;
    rod.temperature = active.then_some(TemperatureLoad {
        upper_or_left: upper,
        lower_or_right: lower,
    });
    changed(document);
    Ok(())
}

fn document_set_diagram(
    document: &mut Document,
    rod: u32,
    field: u8,
    kind: u8,
    left: f64,
    right: f64,
    q_signed: f64,
    extremum: bool,
) -> Result<(), String> {
    let kind = match kind {
        0 => DiagramKind::Constant,
        1 => DiagramKind::Linear,
        2 => DiagramKind::Parabolic,
        _ => return Err("тип эпюры неизвестен".into()),
    };
    if !q_signed.is_finite() {
        return Err("q некорректно".into());
    }
    let selected = document
        .data
        .model
        .rods
        .get(rod as usize)
        .ok_or("стержень не найден")?;
    let reverse = document.data.model.local_axis_starts_at_end(selected)?;
    let sign = if reverse && matches!(field, 0 | 3 | 4 | 5) {
        -1.0
    } else {
        1.0
    };
    let (left, right, q_signed) = if reverse {
        (sign * right, sign * left, sign * q_signed)
    } else {
        (left, right, q_signed)
    };
    let q = (kind == DiagramKind::Parabolic).then_some(q_signed.abs());
    let q_fiber = if kind == DiagramKind::Parabolic {
        Some(if q_signed < 0.0 {
            FiberSide::UpperOrLeft
        } else {
            FiberSide::LowerOrRight
        })
    } else {
        None
    };
    let diagram = Diagram::new(
        kind,
        Ordinate::from_signed(left)?,
        Ordinate::from_signed(right)?,
        q,
        q_fiber,
        extremum && kind == DiagramKind::Parabolic,
    )?;
    let rod = document
        .data
        .model
        .rods
        .get_mut(rod as usize)
        .ok_or("стержень не найден")?;
    *selected_diagram_mut(rod, field).ok_or("неизвестная эпюра")? = diagram;
    changed(document);
    Ok(())
}

fn document_set_support_motion(
    document: &mut Document,
    node: u32,
    direction: u8,
    normal_deg: f64,
    displacement: f64,
    rx: f64,
    ry: f64,
    rphi: f64,
) -> Result<(), String> {
    if node as usize >= document.data.model.nodes.len() {
        return Err("точка не найдена".into());
    }
    if ![normal_deg, displacement, rx, ry, rphi]
        .iter()
        .all(|value| value.is_finite())
    {
        return Err("параметры связи должны быть конечными".into());
    }
    let direction = match direction {
        0 => SupportDirection::Horizontal,
        1 => SupportDirection::Vertical,
        2 => SupportDirection::Rotation,
        3 => SupportDirection::Normal,
        _ => return Err("неизвестное направление опорной связи".into()),
    };
    let supports = &mut document.data.model.supports;
    supports.retain(|item| item.node != node as usize || item.direction != direction);
    supports.push(SupportMotion {
        node: node as usize,
        direction,
        normal_deg,
        displacement,
        unit_x_reaction: rx,
        unit_y_reaction: ry,
        unit_rotation_reaction: rphi,
    });
    changed(document);
    Ok(())
}

fn document_remove_support_motion(
    document: &mut Document,
    node: u32,
    direction: u8,
) -> Result<(), String> {
    let before = document.data.model.supports.len();
    document.data.model.supports.retain(|motion| {
        motion.node != node as usize
            || match motion.direction {
                SupportDirection::Horizontal => 0,
                SupportDirection::Vertical => 1,
                SupportDirection::Rotation => 2,
                SupportDirection::Normal => 3,
            } != direction
    });
    if document.data.model.supports.len() == before {
        return Err("связь не найдена".into());
    }
    changed(document);
    Ok(())
}

fn document_recalculate_kinematic_reactions(document: &mut Document) -> Result<(), String> {
    let mut input = document.data.fem.clone();
    input.reconcile(&document.data.model);
    if !input.units.x && !input.units.y && !input.units.rotation {
        return Err("Выберите хотя бы одно направление единичной системы".into());
    }
    let result = input.solve(&document.data.model)?;
    let mut updated = document.data.model.clone();
    updated.supports = result.kinematic_supports(&updated, &input)?;
    updated.validate()?;
    document.data.model = updated;
    changed(document);
    Ok(())
}

fn document_set_effects(document: &mut Document, force: bool, thermal: bool, kinematic: bool) {
    document.data.effects = EffectsSelection {
        force,
        thermal,
        kinematic,
    };
    document.revision += 1;
}

fn document_set_rounding(document: &mut Document, enabled: bool, decimals: u8) {
    document.data.calculation_rounding = enabled;
    document.data.calculation_decimals = decimals.min(10);
    document.revision += 1;
}

fn document_set_unit_selection(document: &mut Document, x: bool, y: bool, phi: bool) {
    document.data.fem.units.x = x;
    document.data.fem.units.y = y;
    document.data.fem.units.rotation = phi;
    changed(document);
}

fn document_solve_fem(document: &mut Document) -> Result<(), String> {
    document.data.fem.reconcile(&document.data.model);
    let result = document.data.fem.solve(&document.data.model)?;
    document.fem_result = Some(result);
    Ok(())
}

fn document_transfer_fem(document: &mut Document) -> Result<(), String> {
    let result = document
        .fem_result
        .as_ref()
        .ok_or("сначала выполните расчёт МКЭ")?;
    let decimals = document
        .data
        .calculation_rounding
        .then_some(document.data.calculation_decimals);
    document.data.model =
        result.apply_to_model_with_rounding(&document.data.model, &document.data.fem, decimals)?;
    document.revision += 1;
    Ok(())
}

fn document_save(document: &mut Document, path: &str) -> Result<String, String> {
    let path = if path.is_empty() {
        document.path.clone().ok_or("выберите файл проекта")?
    } else {
        PathBuf::from(path)
    };
    let saved = save_project_to_path(&path, &document.data)?;
    document.path = Some(saved.clone());
    Ok(saved.to_string_lossy().into_owned())
}

fn force_report_diagrams(diagrams: Vec<ffi::ForceReportDiagramDto>) -> Vec<ForceReportDiagram> {
    diagrams
        .into_iter()
        .map(|diagram| ForceReportDiagram {
            stage: diagram.stage,
            unit_case: diagram.unit_case as usize,
            field: diagram.field,
            png: diagram.png,
        })
        .collect()
}

fn document_export_word(
    document: &Document,
    diagrams: Vec<ffi::ForceReportDiagramDto>,
) -> Result<String, String> {
    let diagrams = force_report_diagrams(diagrams);
    let path = document.path.as_ref().ok_or("сначала сохраните проект")?;
    if document.fem_result.is_none() {
        let force_method = document
            .force_method_result
            .as_ref()
            .ok_or("сначала выполните расчёт МКЭ или метод сил")?;
        let bytes = build_force_method_word_report_with_diagrams(
            &document.data.model,
            &document.data.fem,
            force_method,
            &diagrams,
        )?;
        let output = save_word_report_for_path(path, &bytes)?;
        return Ok(output.to_string_lossy().into_owned());
    }
    let fem = document.fem_result.as_ref().expect("проверено выше");
    let decimals = document
        .data
        .calculation_rounding
        .then_some(document.data.calculation_decimals);
    let bytes = build_unified_word_report_with_force_method_and_diagrams(
        &document.data.model,
        &document.data.fem,
        fem,
        document.force_method_result.as_ref(),
        document.data.rigidity,
        document.data.thermal_expansion,
        document.data.effects,
        decimals,
        &diagrams,
    )?;
    let output = save_word_report_for_path(path, &bytes)?;
    Ok(output.to_string_lossy().into_owned())
}

fn document_export_fem_word(document: &Document, section_flags: u8) -> Result<String, String> {
    let path = document.path.as_ref().ok_or("сначала сохраните проект")?;
    let result = document
        .fem_result
        .as_ref()
        .ok_or("сначала выполните расчёт МКЭ")?;
    let sections = FemReportSections {
        geometry: section_flags & 1 != 0,
        loads: section_flags & 2 != 0,
        stability: section_flags & 4 != 0,
        reactions: section_flags & 8 != 0,
        actual_diagrams: section_flags & 16 != 0,
        unit_diagrams: section_flags & 32 != 0,
    };
    let bytes = build_fem_word_report(&document.data.model, &document.data.fem, result, sections)?;
    let output = save_fem_word_report_for_path(path, &bytes)?;
    Ok(output.to_string_lossy().into_owned())
}

fn document_export_force_method_word(
    document: &Document,
    diagrams: Vec<ffi::ForceReportDiagramDto>,
) -> Result<String, String> {
    let path = document.path.as_ref().ok_or("сначала сохраните проект")?;
    let result = document
        .force_method_result
        .as_ref()
        .ok_or("сначала выполните метод сил")?;
    let diagrams = force_report_diagrams(diagrams);
    let bytes = build_force_method_word_report_with_diagrams(
        &document.data.model,
        &document.data.fem,
        result,
        &diagrams,
    )?;
    let output = save_force_method_word_report_for_path(path, &bytes)?;
    Ok(output.to_string_lossy().into_owned())
}

fn import_xlsx_draft(path: &str) -> Result<Box<ImportDraft>, String> {
    import_xlsx(Path::new(path))
        .map(|imported| Box::new(ImportDraft { imported }))
        .map_err(|errors| {
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        })
}

fn import_csv_draft(path: &str) -> Result<Box<ImportDraft>, String> {
    import_csv_directory(Path::new(path))
        .map(|imported| Box::new(ImportDraft { imported }))
        .map_err(|errors| {
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        })
}

fn import_draft_summary(draft: &ImportDraft) -> String {
    let mut text = format!(
        "Точек: {}, стержней: {}.\n",
        draft.imported.model.nodes.len(),
        draft.imported.model.rods.len()
    );
    for (name, count) in &draft.imported.counts {
        text.push_str(&format!("{name}: {count} строк\n"));
    }
    text
}

fn import_draft_nodes(draft: &ImportDraft) -> Vec<ffi::NodeDto> {
    let temp = Document {
        data: ProjectData {
            model: draft.imported.model.clone(),
            fem: draft.imported.fem.clone(),
            ..blank_data()
        },
        path: None,
        fem_result: None,
        force_method_result: None,
        floor_result: None,
        revision: 0,
        migration_warning: String::new(),
    };
    document_nodes(&temp)
}

fn import_draft_rods(draft: &ImportDraft) -> Vec<ffi::RodDto> {
    let temp = Document {
        data: ProjectData {
            model: draft.imported.model.clone(),
            fem: draft.imported.fem.clone(),
            ..blank_data()
        },
        path: None,
        fem_result: None,
        force_method_result: None,
        floor_result: None,
        revision: 0,
        migration_warning: String::new(),
    };
    document_rods(&temp)
}

fn document_apply_import(document: &mut Document, draft: Box<ImportDraft>) {
    document.data.model = draft.imported.model;
    document.data.fem = draft.imported.fem;
    document.data.rigidity = Rigidity::Symbolic;
    document.data.thermal_expansion = ThermalExpansion::Symbolic;
    document.path = None;
    changed(document);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_epure_product_bridge_preserves_signed_q_and_samples() {
        let parabola = ffi::DiagramDto {
            kind: 2,
            left: 0.0,
            right: 0.0,
            q_signed: -2.0,
            extremum: false,
        };
        let constant = ffi::DiagramDto {
            kind: 0,
            left: 3.0,
            right: 3.0,
            q_signed: 0.0,
            extremum: false,
        };
        let result = multiply_epure_pair(4.0, &parabola, &constant).unwrap();
        assert_eq!(result.method, 1);
        assert_eq!(result.samples.len(), 81);
        assert_eq!(result.first_middle, -4.0);
        assert!((result.integral + 32.0).abs() < 1e-10);
    }

    #[test]
    fn full_section_cut_final_curve_uses_original_member_coordinates() {
        let mut document = new_document();
        document_add_node(&mut document, "A", 0.0, 0.0).unwrap();
        document_add_node(&mut document, "B", 4.0, 0.0).unwrap();
        document_add_rod(&mut document, "AB", 0, 1).unwrap();
        document_set_fem_node(&mut document, 0, 1, 90.0, 0.0, 0.0, 0.0).unwrap();
        document_set_fem_node(&mut document, 1, 1, 90.0, 0.0, 0.0, 0.0).unwrap();
        document_set_fem_rod(&mut document, 0, 0.0, -2.0, 800.0, 120.0).unwrap();
        document_add_point_load(&mut document, 0, 0.75, 0.0, -1.0, 2.0).unwrap();
        document_solve_force_method(
            &mut document,
            vec![],
            vec![],
            vec![],
            vec![ffi::ForceSectionCutDto {
                rod_index: 0,
                position: 0.35,
            }],
            false,
            false,
            true,
            true,
            false,
            false,
        )
        .unwrap();
        let curve = document_force_method_curve(&document, 2, 0, 0);
        assert!(curve.len() > 160);
        assert!(curve.iter().all(|point| point.rod_index == 0));
        assert_eq!(curve.first().unwrap().t, 0.0);
        assert_eq!(curve.last().unwrap().t, 1.0);
        assert!(curve.windows(2).all(|pair| pair[0].t <= pair[1].t));
        assert!(curve.iter().any(|point| (point.t - 0.35).abs() < 1e-12));
        let loads = document_force_method_point_loads(&document);
        assert_eq!(loads.len(), 1);
        assert_eq!(loads[0].rod, 1);
        assert!((loads[0].xi - (0.75 - 0.35) / 0.65).abs() < 1e-12);
        let left = document_force_method_ordinate(&document, 2, 0, 0, 0, 0.75, 0).unwrap();
        let right = document_force_method_ordinate(&document, 2, 0, 0, 0, 0.75, 1).unwrap();
        assert!((left - right).abs() > 1.0);
        let redundants = document_force_method_redundants(&document);
        let summed_curve = document_force_method_curve(&document, 7, 0, 0);
        let summed_reactions = document_force_method_reactions(&document, 7, 0);
        let unit_reactions = (0..redundants.len())
            .map(|index| document_force_method_reactions(&document, 1, index as u32))
            .collect::<Vec<_>>();
        for reaction in summed_reactions {
            let x = unit_reactions
                .iter()
                .map(|case| case[reaction.node_index as usize].x)
                .sum::<f64>();
            let y = unit_reactions
                .iter()
                .map(|case| case[reaction.node_index as usize].y)
                .sum::<f64>();
            let mz = unit_reactions
                .iter()
                .map(|case| case[reaction.node_index as usize].mz)
                .sum::<f64>();
            assert!((reaction.x - x).abs() < 1e-10);
            assert!((reaction.y - y).abs() < 1e-10);
            assert!((reaction.mz - mz).abs() < 1e-10);
        }
        assert_eq!(
            summed_curve.len(),
            document_force_method_curve(&document, 1, 0, 0).len()
        );
        for t in [0.0, 0.2, 0.35, 0.6, 0.75, 1.0] {
            for side in [0, 1] {
                for field in 0..3 {
                    let expected = (0..redundants.len())
                        .map(|index| {
                            document_force_method_ordinate(
                                &document,
                                1,
                                index as u32,
                                field,
                                0,
                                t,
                                side,
                            )
                            .unwrap()
                        })
                        .sum::<f64>();
                    let combined =
                        document_force_method_ordinate(&document, 7, 0, field, 0, t, side).unwrap();
                    assert!(
                        (combined - expected).abs() < 1e-8,
                        "field={field} t={t} side={side} combined={combined} expected={expected}"
                    );
                }
                let sum = document_force_method_ordinate(
                    &document,
                    4,
                    redundants.len() as u32,
                    0,
                    0,
                    t,
                    side,
                )
                .unwrap();
                let final_value =
                    document_force_method_ordinate(&document, 2, 0, 0, 0, t, side).unwrap();
                assert!((sum - final_value).abs() < 1e-10);
                for (index, redundant) in redundants.iter().enumerate() {
                    let unit =
                        document_force_method_ordinate(&document, 1, index as u32, 0, 0, t, side)
                            .unwrap();
                    let contribution =
                        document_force_method_ordinate(&document, 3, index as u32, 0, 0, t, side)
                            .unwrap();
                    assert!((contribution - redundant * unit).abs() < 1e-10);
                    let before =
                        document_force_method_ordinate(&document, 4, index as u32, 0, 0, t, side)
                            .unwrap();
                    let after = document_force_method_ordinate(
                        &document,
                        4,
                        index as u32 + 1,
                        0,
                        0,
                        t,
                        side,
                    )
                    .unwrap();
                    assert!((after - before - contribution).abs() < 1e-8,
                        "t={t} side={side} index={index} before={before} contribution={contribution} after={after}");
                }
            }
        }
    }

    #[test]
    fn thermal_only_force_method_exposes_symbolic_x_and_its_moment_contribution() {
        let mut document = new_document();
        for (id, x) in [("A", 0.0), ("B", 2.0), ("C", 4.0)] {
            document_add_node(&mut document, id, x, 0.0).unwrap();
        }
        document_add_rod(&mut document, "AB", 0, 1).unwrap();
        document_add_rod(&mut document, "BC", 1, 2).unwrap();
        document_set_fem_node(&mut document, 0, 1, 90.0, 0.0, 0.0, 0.0).unwrap();
        document_set_fem_node(&mut document, 2, 3, 90.0, 0.0, 0.0, 0.0).unwrap();
        document_set_temperature(&mut document, 0, true, 10.0, 0.0).unwrap();
        document_solve_force_method(
            &mut document,
            vec![ffi::ForceSupportReleaseDto {
                node_index: 2,
                primary_support: 0,
                normal_deg: 90.0,
            }],
            vec![],
            vec![],
            vec![],
            false,
            false,
            false,
            false,
            true,
            false,
        )
        .unwrap();
        assert_eq!(
            document_force_method_redundant_component(&document, 3, 0),
            0.0
        );
        assert_ne!(
            document_force_method_redundant_component(&document, 9, 0),
            0.0
        );
        let unit = document_force_method_ordinate(&document, 1, 0, 0, 0, 0.5, 0).unwrap();
        let contribution = document_force_method_ordinate(&document, 9, 0, 0, 0, 0.5, 0).unwrap();
        let coefficient = document_force_method_redundant_component(&document, 9, 0);
        assert!((contribution - coefficient * unit).abs() < 1e-10);
        let partial = document_force_method_ordinate(&document, 11, 1, 0, 0, 0.5, 0).unwrap();
        assert!((partial - contribution).abs() < 1e-10);
        assert!(document_force_method_curve(&document, 9, 0, 0)
            .iter()
            .any(|sample| sample.value != 0.0));
        assert!(!document_force_method_details(&document, 1)
            .contains("Дополнительно к численной системе"));

        document.data.thermal_expansion = ThermalExpansion::Numeric(1.0e-22);
        document_solve_force_method(
            &mut document,
            vec![ffi::ForceSupportReleaseDto {
                node_index: 2,
                primary_support: 0,
                normal_deg: 90.0,
            }],
            vec![],
            vec![],
            vec![],
            true,
            false,
            false,
            false,
            true,
            false,
        )
        .unwrap();
        assert_ne!(
            document_force_method_redundant_component(&document, 8, 0),
            0.0
        );
        assert!(document_force_method_curve(&document, 8, 0, 0)
            .iter()
            .any(|sample| sample.value != 0.0));
        for section in [1, 4, 6] {
            let details = document_force_method_details(&document, section);
            assert!(!details.contains("e-"), "section {section}: {details}");
            assert!(!details.contains("e+"), "section {section}: {details}");
        }
        assert!(document_force_method_details(&document, 1).contains("Δ1t = 0.00"));
        document
            .force_method_result
            .as_mut()
            .unwrap()
            .educational_rounding = false;
        assert!(document_force_method_details(&document, 1).contains("e-"));
    }

    #[test]
    fn editing_fem_ei_releases_only_generated_assignment() {
        let mut document = new_document();
        for (id, x) in [("A", 0.0), ("B", 2.0), ("C", 4.0)] {
            document_add_node(&mut document, id, x, 0.0).unwrap();
        }
        document_add_rod(&mut document, "AB", 0, 1).unwrap();
        document_add_rod(&mut document, "BC", 1, 2).unwrap();
        document_set_fem_node(&mut document, 0, 1, 90.0, 0.0, 0.0, 0.0).unwrap();
        document_set_fem_node(&mut document, 1, 0, 90.0, 0.0, -10.0, 0.0).unwrap();
        document_set_fem_node(&mut document, 2, 3, 90.0, 0.0, 0.0, 0.0).unwrap();
        for index in 0..2 {
            document_set_fem_rod(&mut document, index, 0.0, 0.0, 1000.0, 100.0).unwrap();
        }
        document_solve_fem(&mut document).unwrap();
        document_transfer_fem(&mut document).unwrap();
        assert!(document.data.model.rods[1].rigidity_preset_id.is_some());
        document_set_fem_rod(&mut document, 1, 0.0, 0.0, 1000.0, 200.0).unwrap();
        assert!(document.data.model.rods[1].rigidity_preset_id.is_none());
        document_solve_fem(&mut document).unwrap();
        assert!(
            (document.fem_result.as_ref().unwrap().actual.reactions[2][1] - 10.0 / 3.0).abs()
                < 1e-8
        );
        document_transfer_fem(&mut document).unwrap();
        let assigned = document.data.model.rods[1].rigidity_preset_id.unwrap();
        let preset = document
            .data
            .model
            .rigidity_presets
            .iter_mut()
            .find(|preset| preset.id == assigned)
            .unwrap();
        preset.value.numeric = false;
        preset.value.symbolic_factor = 2.0;
        document_set_fem_rod(&mut document, 1, 0.0, 0.0, 1000.0, 300.0).unwrap();
        assert_eq!(
            document.data.model.rods[1].rigidity_preset_id,
            Some(assigned)
        );
    }

    #[test]
    fn hover_ordinate_uses_exact_parabola_between_rendered_samples() {
        let mut document = new_document();
        document_add_node(&mut document, "A", 0.0, 0.0).unwrap();
        document_add_node(&mut document, "B", 4.0, 0.0).unwrap();
        document_add_rod(&mut document, "AB", 0, 1).unwrap();
        document_set_diagram(&mut document, 0, 0, 2, 0.0, 0.0, 100.0, true).unwrap();
        let exact = document_manual_ordinate(&document, 0, 0, 0.013).unwrap();
        assert!((exact - 800.0 * 0.013 * 0.987).abs() < 1e-10);
        let curve = document_manual_curve(&document, 0);
        let linear = curve[0].value + (curve[1].value - curve[0].value) * (0.013 / 0.025);
        assert!((exact - linear).abs() > 0.1);
        assert!(document_manual_ordinate(&document, 0, 0, 1.1).is_err());
    }

    #[test]
    fn hover_ordinate_uses_fem_section_at_point_load_jump() {
        let mut document = new_document();
        document_add_node(&mut document, "A", 0.0, 0.0).unwrap();
        document_add_node(&mut document, "B", 4.0, 0.0).unwrap();
        document_add_rod(&mut document, "AB", 0, 1).unwrap();
        document_set_fem_node(&mut document, 0, 1, 90.0, 0.0, 0.0, 0.0).unwrap();
        document_add_point_load(&mut document, 0, 0.5, 0.0, -2.0, 0.0).unwrap();
        document_solve_fem(&mut document).unwrap();
        let left = document_fem_ordinate(&document, 0, 2, 0, 0.4999).unwrap();
        let right = document_fem_ordinate(&document, 0, 2, 0, 0.5001).unwrap();
        assert!(((right - left).abs() - 2.0).abs() < 1e-10);
        assert!(document_fem_ordinate(&document, 0, 3, 0, 0.5).is_err());
    }

    #[test]
    fn kinematic_reactions_follow_selected_target_without_transferring_diagrams() {
        let mut document = new_document();
        document_add_node(&mut document, "A", 0.0, 0.0).unwrap();
        document_add_node(&mut document, "B", 2.0, 0.0).unwrap();
        document_add_rod(&mut document, "AB", 0, 1).unwrap();
        document_set_fem_node(&mut document, 0, 1, 90.0, 0.0, 0.0, 0.0).unwrap();
        document_add_point_load(&mut document, 0, 0.5, 0.0, -2.0, 0.0).unwrap();
        document.data.fem.units.y = false;
        document.data.fem.units.rotation = false;
        document_set_target(&mut document, 1).unwrap();
        document_set_support_motion(&mut document, 0, 0, 90.0, 0.03, 0.0, 0.0, 0.0).unwrap();
        document_recalculate_kinematic_reactions(&mut document).unwrap();

        assert_eq!(document.data.model.supports.len(), 3);
        assert!(!document.data.fem.units.rotation);
        let horizontal = document
            .data
            .model
            .supports
            .iter()
            .find(|support| support.direction == SupportDirection::Horizontal)
            .unwrap();
        assert_eq!(horizontal.displacement, 0.03);
        assert!((horizontal.unit_x_reaction + 1.0).abs() < 1e-10);
        assert_eq!(horizontal.unit_y_reaction, 0.0);
        assert_eq!(document.data.model.rods[0].load_diagram, Diagram::default());
        assert!(document_results(&document)
            .unwrap()
            .iter()
            .all(|line| line.component == 0));
        let displacement =
            calculate_kinematic_displacement_components_with_rounding(&document.data.model, None)
                .unwrap();
        assert!((displacement.horizontal.total - 0.03).abs() < 1e-10);

        document_set_rounding(&mut document, true, 2);
        document_set_support_motion(&mut document, 0, 0, 90.0, 0.00001, 0.0, 0.0, 0.0).unwrap();
        document_recalculate_kinematic_reactions(&mut document).unwrap();
        let line = document_results(&document)
            .unwrap()
            .into_iter()
            .find(|line| line.effect == 2 && line.component == 0)
            .unwrap();
        assert_eq!(line.value, "0.00001");
        assert!(line.details.contains("0.00001"));
    }

    #[test]
    fn axis_mode_setting_updates_all_rods_and_rejects_unknown_mode() {
        let mut document = new_document();
        document_add_node(&mut document, "A", 2.0, 0.0).unwrap();
        document_add_node(&mut document, "B", 0.0, 0.0).unwrap();
        document_add_rod(&mut document, "AB", 0, 1).unwrap();
        assert_eq!(document_settings(&document).local_axis_mode, 0);
        assert!(!document_rods(&document)[0].local_axis_from_end);

        document_set_local_axis_mode(&mut document, 1).unwrap();
        assert_eq!(document_settings(&document).local_axis_mode, 1);
        assert!(document_rods(&document)[0].local_axis_from_end);
        assert!(document_set_local_axis_mode(&mut document, 2).is_err());
    }

    #[test]
    fn eai_catalog_assignment_is_atomic_and_uses_derived_values() {
        let mut document = new_document();
        document_replace_stiffness_presets(
            &mut document,
            vec![ffi::StiffnessPresetDto {
                id: 1,
                name: "Набор".into(),
                numeric: true,
                factor: 1.0,
                mantissa: 12.0,
                exponent: 3,
                area: 1600.0,
                inertia: 213333.33,
                all_analytical: false,
            }],
        )
        .unwrap();
        document_add_node(&mut document, "A", 0.0, 0.0).unwrap();
        document_add_node(&mut document, "B", 2.0, 0.0).unwrap();
        document_add_rod(&mut document, "AB", 0, 1).unwrap();
        document_assign_stiffness_and_alpha(&mut document, vec![1], vec![-1]).unwrap();
        assert_eq!(document_rods(&document)[0].stiffness_preset, 1);
        assert_eq!(
            document
                .data
                .model
                .effective_member_ea(&document.data.model.rods[0], 0.0)
                .unwrap(),
            (19_200_000.0, true)
        );
        assert!(document_member_stiffness_display(&document, 0).contains("EA=19200000.00"));
        assert!(document_replace_stiffness_presets(&mut document, vec![]).is_err());
        assert_eq!(document_rods(&document)[0].stiffness_preset, 1);
        document_assign_stiffness_and_alpha(&mut document, vec![-1], vec![-1]).unwrap();
        assert_eq!(document_rods(&document)[0].stiffness_preset, -1);
    }

    #[test]
    fn manual_diagram_editor_uses_local_axis_for_reversed_rod() {
        let mut document = new_document();
        document.data.model.local_axis_mode = LocalAxisMode::RightOrUp;
        document_add_node(&mut document, "A", 4.0, 0.0).unwrap();
        document_add_node(&mut document, "B", 0.0, 0.0).unwrap();
        document_add_rod(&mut document, "AB", 0, 1).unwrap();
        assert!(document_rods(&document)[0].local_axis_from_end);

        document_set_diagram(&mut document, 0, 0, 2, 2.0, 6.0, 4.0, true).unwrap();
        let moment = document_diagram(&document, 0, 0).unwrap();
        assert_eq!((moment.left, moment.right), (2.0, 6.0));
        assert_eq!(moment.q_signed, 4.0);
        let stored = &document.data.model.rods[0].load_diagram;
        assert_eq!((stored.left_value(), stored.right_value()), (-6.0, -2.0));
        assert_eq!(stored.q_fiber, Some(FiberSide::UpperOrLeft));
        let curve = document_manual_curve(&document, 0);
        assert_eq!((curve[0].value, curve[40].value), (6.0, 2.0));
        assert_eq!(curve[20].value, 12.0);

        document_set_diagram(&mut document, 0, 1, 1, 3.0, 5.0, 0.0, false).unwrap();
        let axial = document_diagram(&document, 0, 1).unwrap();
        assert_eq!((axial.left, axial.right), (3.0, 5.0));
        document_set_local_axis_inverted(&mut document, 0, true).unwrap();
        assert!(!document_rods(&document)[0].local_axis_from_end);

        document.data.fem.members[0].point_loads.push(PointLoad {
            xi: 0.25,
            fx: 1.0,
            fy: 0.0,
            mz: 0.0,
        });
        let before = document_manual_curve(&document, 0);
        document_set_rod(&mut document, 0, "AB", 1, 0, 0.5, false, false, -1, -1).unwrap();
        let after = document_manual_curve(&document, 0);
        assert_eq!(before[0].value, after[40].value);
        assert_eq!(before[20].value, after[20].value);
        assert_eq!(before[40].value, after[0].value);
        assert_eq!(document.data.fem.members[0].point_loads[0].xi, 0.75);
    }

    #[test]
    fn swapping_rod_ends_keeps_hinge_at_the_same_node() {
        let mut document = new_document();
        document_add_node(&mut document, "A", 0.0, 0.0).unwrap();
        document_add_node(&mut document, "B", 1.0, 0.0).unwrap();
        document_add_node(&mut document, "C", 2.0, 0.0).unwrap();
        document_add_rod(&mut document, "AB", 0, 1).unwrap();
        document_add_rod(&mut document, "BC", 1, 2).unwrap();
        document_set_rod(&mut document, 0, "AB", 0, 1, 0.5, false, true, -1, -1).unwrap();
        assert!(document.data.model.is_internal_hinge_node(1));
        document_set_rod(&mut document, 0, "AB", 1, 0, 0.5, false, true, -1, -1).unwrap();
        assert!(document.data.model.rods[0].release_start_moment);
        assert!(!document.data.model.rods[0].release_end_moment);
        assert!(document.data.model.is_internal_hinge_node(1));
    }

    #[test]
    fn property_table_replaces_both_catalogues_and_assignments_atomically() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/example-frame.mohr.ron");
        let mut document = load_document(path.to_str().unwrap()).unwrap();
        let rod_count = document.data.model.rods.len();
        let rigidity = vec![
            ffi::PropertyDto {
                id: 10,
                name: "Основная EI".into(),
                numeric: false,
                factor: 2.0,
                mantissa: 1.0,
                exponent: 0,
            },
            ffi::PropertyDto {
                id: 11,
                name: "Численная EI".into(),
                numeric: true,
                factor: 1.0,
                mantissa: 3.0,
                exponent: 5,
            },
        ];
        let thermal = vec![
            ffi::PropertyDto {
                id: 20,
                name: "Основная α".into(),
                numeric: false,
                factor: 1.5,
                mantissa: 1.0,
                exponent: -5,
            },
            ffi::PropertyDto {
                id: 21,
                name: "Численная α".into(),
                numeric: true,
                factor: 1.0,
                mantissa: 1.2,
                exponent: -5,
            },
        ];
        let ei_ids = (0..rod_count)
            .map(|index| if index % 2 == 0 { 10 } else { 11 })
            .collect();
        let alpha_ids = (0..rod_count)
            .map(|index| if index % 2 == 0 { 21 } else { 20 })
            .collect();
        document_replace_properties(&mut document, rigidity, thermal, ei_ids, alpha_ids).unwrap();
        assert_eq!(
            document.data.model.rigidity_presets[0]
                .value
                .symbolic_factor,
            2.0
        );
        assert_eq!(document.data.model.thermal_presets[1].value.exponent, -5);
        assert_eq!(document.data.model.rods[0].rigidity_preset_id, Some(10));
        assert_eq!(document.data.model.rods[0].thermal_preset_id, Some(21));

        let unchanged = document.data.clone();
        let revision = document.revision;
        let bad_rigidity = vec![
            ffi::PropertyDto {
                id: 10,
                name: "Дубликат".into(),
                numeric: false,
                factor: 1.0,
                mantissa: 1.0,
                exponent: 0,
            },
            ffi::PropertyDto {
                id: 10,
                name: "Дубликат".into(),
                numeric: false,
                factor: 1.0,
                mantissa: 1.0,
                exponent: 0,
            },
        ];
        let thermal = document_properties(&document, true);
        assert!(document_replace_properties(
            &mut document,
            bad_rigidity,
            thermal,
            vec![10; rod_count],
            vec![20; rod_count]
        )
        .is_err());
        assert_eq!(document.data, unchanged);
        assert_eq!(document.revision, revision);
    }

    #[test]
    fn legacy_example_survives_bridge_save_and_reopen() {
        let original =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/example-frame.mohr.ron");
        let mut document = load_document(original.to_str().unwrap()).unwrap();
        let before = document_results(&document).unwrap();
        assert_eq!(before.len(), 9);
        let horizontal = before
            .iter()
            .find(|line| line.effect == 0 && line.component == 0)
            .unwrap();
        assert_eq!(horizontal.value, "310 / 6EI");
        assert!(horizontal.details.contains("AB"));
        assert!(horizontal.details.contains("BC"));
        assert!(horizontal.details.contains("CD"));
        let middle = document_manual_curve(&document, 0)
            .into_iter()
            .find(|point| point.rod_index == 1 && (point.t - 0.5).abs() < 1e-12)
            .unwrap();
        assert!((middle.value + 27.5).abs() < 1e-12);
        let folder = std::env::temp_dir().join(format!("mohr-qt-bridge-{}", std::process::id()));
        let target = folder.join("roundtrip.mohr.ron");
        let saved = document_save(&mut document, target.to_str().unwrap()).unwrap();
        let reopened = load_document(&saved).unwrap();
        let after = document_results(&reopened).unwrap();
        for (left, right) in before.iter().zip(&after) {
            assert_eq!(
                (left.effect, left.component),
                (right.effect, right.component)
            );
            assert_eq!(left.value, right.value);
            assert_eq!(left.details, right.details);
        }
        assert_eq!(
            document_nodes(&document).len(),
            document_nodes(&reopened).len()
        );
        assert_eq!(
            document_rods(&document).len(),
            document_rods(&reopened).len()
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn combined_geometry_edit_is_atomic_and_preserves_engineering_rows() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/example-frame.mohr.ron");
        let mut document = load_document(path.to_str().unwrap()).unwrap();
        document_set_fem_node(&mut document, 0, 1, 90.0, 12.0, 0.0, 0.0).unwrap();
        document_add_point_load(&mut document, 0, 0.4, 2.0, 0.0, 0.0).unwrap();
        let original = document.data.clone();
        let revision = document.revision;
        let mut nodes = document_nodes(&document)
            .into_iter()
            .map(|node| ffi::GeometryNodeDto {
                source_index: node.index as i32,
                id: node.id,
                x: node.x,
                y: node.y,
                support: node.support,
                normal_deg: node.normal_deg,
                fx: node.fx,
                fy: node.fy,
                mz: node.mz,
            })
            .collect::<Vec<_>>();
        let rods = document_rods(&document)
            .into_iter()
            .map(|rod| ffi::GeometryRodDto {
                source_index: rod.index as i32,
                id: rod.id,
                start: rod.start,
                end: rod.end,
                h: rod.h,
                hinge_start: rod.hinge_start,
                hinge_end: rod.hinge_end,
                qx: rod.qx,
                qy: rod.qy,
                ea: rod.ea,
                ei: rod.ei,
                has_temperature: rod.has_temperature,
                t_upper: rod.t_upper,
                t_lower: rod.t_lower,
            })
            .collect::<Vec<_>>();
        let loads = document_point_loads(&document)
            .into_iter()
            .map(|load| ffi::GeometryPointLoadDto {
                rod: load.rod,
                xi: load.xi,
                fx: load.fx,
                fy: load.fy,
                mz: load.mz,
            })
            .collect::<Vec<_>>();
        nodes[1].x = nodes[0].x;
        nodes[1].y = nodes[0].y;
        assert!(document_replace_geometry(
            &mut document,
            nodes.clone(),
            rods.clone(),
            loads.clone()
        )
        .is_err());
        assert_eq!(document.data, original);
        assert_eq!(document.revision, revision);
        nodes[1].id = "B2".into();
        nodes[1].x = 0.0;
        nodes[1].y = 2.0;
        nodes[0].fy = -7.0;
        let mut rods = rods;
        rods[0].qy = -2.0;
        rods[0].has_temperature = true;
        rods[0].t_upper = 18.0;
        rods[0].t_lower = 9.0;
        let mut loads = loads;
        loads[0].fy = -4.0;
        document_replace_geometry(&mut document, nodes, rods, loads).unwrap();
        assert_eq!(document.data.model.nodes[1].id, "B2");
        assert_eq!(
            document.data.model.rods[1].load_diagram,
            original.model.rods[1].load_diagram
        );
        assert_eq!(document.data.fem.nodes[0].fx, 12.0);
        assert_eq!(document.data.fem.nodes[0].fy, -7.0);
        assert_eq!(document.data.fem.members[0].qy, -2.0);
        assert_eq!(
            document.data.model.rods[0]
                .temperature
                .unwrap()
                .upper_or_left,
            18.0
        );
        assert_eq!(document.data.fem.members[0].point_loads.len(), 1);
        assert_eq!(document.data.fem.members[0].point_loads[0].fy, -4.0);
        assert_eq!(document.data.fem.members[0].end_id, "B2");
        assert!(document.data.fem.is_aligned(&document.data.model));
    }

    #[test]
    fn geometry_edit_remaps_remaining_rows_after_middle_deletion() {
        let mut document = new_document();
        for (id, x) in [("A", 0.0), ("B", 1.0), ("C", 2.0), ("D", 3.0)] {
            document_add_node(&mut document, id, x, 0.0).unwrap();
        }
        for (id, start, end) in [("AB", 0, 1), ("BC", 1, 2), ("CD", 2, 3)] {
            document_add_rod(&mut document, id, start, end).unwrap();
        }
        document.data.fem.members[2].ea = 42.0;
        document.data.model.target_node = 3;
        document.data.model.supports.push(SupportMotion {
            node: 3,
            direction: SupportDirection::Vertical,
            normal_deg: 90.0,
            displacement: 0.01,
            unit_x_reaction: 0.0,
            unit_y_reaction: 1.0,
            unit_rotation_reaction: 0.0,
        });
        let mut nodes = document_nodes(&document)
            .into_iter()
            .map(|node| ffi::GeometryNodeDto {
                source_index: node.index as i32,
                id: node.id,
                x: node.x,
                y: node.y,
                support: node.support,
                normal_deg: node.normal_deg,
                fx: node.fx,
                fy: node.fy,
                mz: node.mz,
            })
            .collect::<Vec<_>>();
        let mut rods = document_rods(&document)
            .into_iter()
            .map(|rod| ffi::GeometryRodDto {
                source_index: rod.index as i32,
                id: rod.id,
                start: rod.start,
                end: rod.end,
                h: rod.h,
                hinge_start: rod.hinge_start,
                hinge_end: rod.hinge_end,
                qx: rod.qx,
                qy: rod.qy,
                ea: rod.ea,
                ei: rod.ei,
                has_temperature: rod.has_temperature,
                t_upper: rod.t_upper,
                t_lower: rod.t_lower,
            })
            .collect::<Vec<_>>();
        nodes.remove(1);
        rods.drain(0..2);
        rods[0].start = 1;
        rods[0].end = 2;
        document_replace_geometry(&mut document, nodes, rods, Vec::new()).unwrap();
        assert_eq!(document.data.model.rods[0].id, "CD");
        assert_eq!(document.data.fem.members[0].ea, 42.0);
        assert_eq!(document.data.model.rods[0].start_node, 1);
        assert_eq!(document.data.model.rods[0].end_node, 2);
        assert_eq!(document.data.model.target_node, 2);
        assert_eq!(document.data.model.supports[0].node, 2);
    }
}

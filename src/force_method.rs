//! Method of forces for plane frames. The original model is never modified.
//!
//! Redundant restraints are selected explicitly. The primary system is solved
//! for the real loads and then for every released unit action. Flexibilities
//! are exact integrals of the piecewise member diagrams.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::{
    fem::{FemProject, LoadCaseResult, SupportKind, UnitSelection},
    piecewise::{ForceQuantity, PiecewiseMemberForces},
    Node, StructuralModel, SupportDirection, ThermalExpansion,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SupportRelease {
    pub node_id: String,
    pub primary_support: SupportKind,
    /// Normal of a new roller or guided support, in degrees from global X.
    pub primary_normal_deg: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HingeCut {
    pub node_id: String,
    /// Rods kept together on the newly created side of the cut.
    pub separated_rods: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SectionCut {
    pub rod_id: String,
    /// Position measured from the stored start of the member, 0 < position < 1.
    pub position: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "ForceMethodRequestCompat")]
pub struct ForceMethodRequest {
    pub support_releases: Vec<SupportRelease>,
    pub hinge_cuts: Vec<HingeCut>,
    /// Стержни с шарнирами на обоих концах, заменяемые парой осевых сил.
    pub member_cuts: Vec<String>,
    /// Full release of two forces and a moment at a section of a frame member.
    pub section_cuts: Vec<SectionCut>,
    pub educational_rounding: bool,
    pub check_symmetry: bool,
    /// Include N·n/EA when all EA values are known numerically.
    pub include_axial: bool,
    #[serde(default = "default_force_effect")]
    pub include_force: bool,
    #[serde(default)]
    pub include_thermal: bool,
    #[serde(default)]
    pub include_kinematic: bool,
}

fn default_force_effect() -> bool {
    true
}

impl Default for ForceMethodRequest {
    fn default() -> Self {
        Self {
            support_releases: Vec::new(),
            hinge_cuts: Vec::new(),
            member_cuts: Vec::new(),
            section_cuts: Vec::new(),
            educational_rounding: false,
            check_symmetry: false,
            include_axial: false,
            include_force: true,
            include_thermal: false,
            include_kinematic: false,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ForceMethodRequestCompat {
    support_releases: Vec<SupportRelease>,
    hinge_cuts: Vec<HingeCut>,
    member_cuts: Vec<String>,
    section_cuts: Vec<SectionCut>,
    #[serde(rename = "tie_releases")]
    legacy_member_cuts: Vec<String>,
    educational_rounding: bool,
    check_symmetry: bool,
    include_axial: bool,
    #[serde(default = "default_force_effect")]
    include_force: bool,
    include_thermal: bool,
    include_kinematic: bool,
}

impl From<ForceMethodRequestCompat> for ForceMethodRequest {
    fn from(mut legacy: ForceMethodRequestCompat) -> Self {
        for id in legacy.legacy_member_cuts {
            if !legacy.member_cuts.contains(&id) {
                legacy.member_cuts.push(id);
            }
        }
        Self {
            support_releases: legacy.support_releases,
            hinge_cuts: legacy.hinge_cuts,
            member_cuts: legacy.member_cuts,
            section_cuts: legacy.section_cuts,
            educational_rounding: legacy.educational_rounding,
            check_symmetry: legacy.check_symmetry,
            include_axial: legacy.include_axial,
            include_force: legacy.include_force,
            include_thermal: legacy.include_thermal,
            include_kinematic: legacy.include_kinematic,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NodalAction {
    pub node: usize,
    pub fx: f64,
    pub fy: f64,
    pub mz: f64,
}

#[derive(Debug, Clone)]
pub struct ReleasedAction {
    pub label: String,
    pub applied: Vec<NodalAction>,
    /// External reaction recovered at a restraint removed from the primary.
    pub support_node: Option<usize>,
    /// Удалённый из основной системы стержень, N которого восстанавливается по X.
    pub cut_rod: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct SectionCutResult {
    pub rod_index: usize,
    pub position: f64,
    pub left_rod: usize,
    pub right_rod: usize,
    pub left_node: usize,
    pub right_node: usize,
}

#[derive(Debug, Clone)]
pub struct FlexibilityTerm {
    pub rod_id: String,
    /// Consecutive integration intervals in the local coordinate of the rod.
    pub parts: Vec<FlexibilityPart>,
    pub bending: f64,
    pub axial: f64,
    pub total: f64,
}

#[derive(Debug, Clone)]
pub struct FlexibilityPart {
    pub start: f64,
    pub end: f64,
    pub bending: f64,
    pub axial: f64,
    pub total: f64,
}

#[derive(Debug, Clone)]
pub struct ThermalForceTerm {
    pub rod_id: String,
    pub removed_member: bool,
    pub upper_or_left: f64,
    pub lower_or_right: f64,
    pub section_height: f64,
    pub moment_area: f64,
    pub normal_area: f64,
    pub bending: f64,
    pub axial: f64,
    /// Numeric value, or coefficient at the common symbolic α₀.
    pub contribution: f64,
    pub symbolic_alpha: bool,
}

#[derive(Debug, Clone)]
pub struct KinematicForceTerm {
    pub node_id: String,
    pub direction: SupportDirection,
    pub normal_deg: f64,
    pub displacement: f64,
    pub unit_reaction: f64,
    pub contribution: f64,
}

#[derive(Debug, Clone)]
pub struct CanonicalEquation {
    pub coefficients: Vec<f64>,
    pub free_term: f64,
    pub result: f64,
    pub residual: f64,
}

#[derive(Debug, Clone)]
pub struct ForceMethodResult {
    pub primary_model: StructuralModel,
    pub primary_input: FemProject,
    pub actions: Vec<ReleasedAction>,
    pub cut_members: Vec<usize>,
    pub section_cuts: Vec<SectionCutResult>,
    pub primary_actual: LoadCaseResult,
    pub unit_cases: Vec<LoadCaseResult>,
    /// Full-precision coefficients used to audit the solved system.
    pub raw_matrix: Vec<Vec<f64>>,
    pub raw_free_terms: Vec<f64>,
    pub raw_force_terms: Vec<f64>,
    pub raw_thermal_terms: Vec<f64>,
    pub raw_kinematic_terms: Vec<f64>,
    /// Coefficients at α₀; kept separate from numeric loads.
    pub raw_symbolic_thermal_terms: Vec<f64>,
    pub recorded_thermal_terms: Vec<f64>,
    pub recorded_kinematic_terms: Vec<f64>,
    pub recorded_symbolic_thermal_terms: Vec<f64>,
    pub thermal_terms: Vec<Vec<ThermalForceTerm>>,
    pub kinematic_terms: Vec<Vec<KinematicForceTerm>>,
    pub symbolic_redundants: Vec<f64>,
    pub thermal_redundants: Vec<f64>,
    pub kinematic_redundants: Vec<f64>,
    pub symbolic_case: Option<LoadCaseResult>,
    /// Coefficients at the common EI base for analytical stiffnesses.
    pub stiffness_redundants: Vec<f64>,
    pub stiffness_case: Option<LoadCaseResult>,
    pub thermal_rhs_scale: f64,
    pub kinematic_rhs_scale: f64,
    pub symbolic_rhs_scale: f64,
    pub canonical_rhs_scale: f64,
    /// Terms for each δᵢⱼ, followed by δᵢP in the final column.
    pub terms: Vec<Vec<Vec<FlexibilityTerm>>>,
    pub equations: Vec<CanonicalEquation>,
    pub redundants: Vec<f64>,
    pub final_case: LoadCaseResult,
    pub original_redundancy: usize,
    pub symmetry: Option<SymmetryCheck>,
    pub used_axial: bool,
    pub included_force: bool,
    pub included_thermal: bool,
    pub included_kinematic: bool,
    pub symbolic_ei: bool,
    pub symbolic_ei_base: String,
    pub educational_rounding: bool,
    /// Canonical equations and recorded terms are multiplied by this common
    /// positive stiffness. X is invariant; the scale keeps classroom numbers
    /// meaningful when EI is, for example, 10⁶.
    pub flexibility_scale: f64,
    pub checks: ForceMethodChecks,
}

#[derive(Debug, Clone, Copy)]
pub struct ForceMethodChecks {
    /// Maximum |δᵢⱼ−δⱼᵢ| before educational rounding.
    pub reciprocity_error: f64,
    pub compatibility_error: f64,
    pub force_balance_x: f64,
    pub force_balance_y: f64,
    pub moment_balance: f64,
    /// Equilibrium of the separate coefficient cases, with zero applied loads.
    pub stiffness_balance: Option<[f64; 3]>,
    pub symbolic_balance: Option<[f64; 3]>,
}

#[derive(Debug, Clone)]
pub struct SymmetryCheck {
    pub symmetric: bool,
    pub description: String,
}

impl ForceMethodResult {
    pub fn max_compatibility_residual(&self) -> f64 {
        self.checks.compatibility_error
    }
}

/// Topological count is a necessary condition. A subsequent primary solve
/// checks the geometry for a mechanism or dependent restraints.
pub fn redundancy_count(model: &StructuralModel, input: &FemProject) -> Result<isize, String> {
    if !input.is_aligned(model) {
        return Err("Геометрия МКЭ не соответствует схеме".into());
    }
    let supports = input
        .nodes
        .iter()
        .map(|node| support_rank(node.support) as isize)
        .sum::<isize>();
    let frame_rods = model.rods.len() as isize;
    let releases = model
        .rods
        .iter()
        .map(|rod| rod.release_start_moment as isize + rod.release_end_moment as isize)
        .sum::<isize>();
    let free_rotations = (0..model.nodes.len())
        .filter(|&node| {
            model.is_internal_hinge_node(node) && !model.has_rotational_connection(node)
        })
        .count();
    let effective_dof = 3 * model.nodes.len() - free_rotations;
    Ok(supports + 3 * frame_rods - effective_dof as isize - releases)
}

pub fn calculate(
    model: &StructuralModel,
    input: &FemProject,
    request: &ForceMethodRequest,
) -> Result<ForceMethodResult, String> {
    calculate_with_expansion(model, input, request, ThermalExpansion::Symbolic)
}

pub fn calculate_with_expansion(
    model: &StructuralModel,
    input: &FemProject,
    request: &ForceMethodRequest,
    expansion: ThermalExpansion,
) -> Result<ForceMethodResult, String> {
    model.validate()?;
    if !input.is_aligned(model) {
        return Err("Перед методом сил обновите модель МКЭ после изменения геометрии".into());
    }
    if !request.include_force && !request.include_thermal && !request.include_kinematic {
        return Err("Выберите хотя бы одно воздействие для метода сил".into());
    }
    let redundancy = redundancy_count(model, input)?;
    if redundancy <= 0 {
        return Err(if redundancy == 0 {
            "Схема статически определима; лишние связи для метода сил отсутствуют".into()
        } else {
            "Схема имеет недостаточно связей или внутренний механизм".into()
        });
    }
    let mut rank_probe = input.clone();
    rank_probe.units = UnitSelection {
        x: false,
        y: false,
        rotation: false,
    };
    for member in &mut rank_probe.members {
        if member.ea == 0.0 {
            member.ea = 1.0;
        }
        if member.ei == 0.0 {
            member.ei = 1.0;
        }
    }
    rank_probe
        .solve_for_force_method(model)
        .map_err(|error| format!("Исходная рама неустойчива или некорректна: {error}"))?;
    let mut primary_model = model.clone();
    let mut primary_input = input.clone();
    primary_input.units = UnitSelection {
        x: false,
        y: false,
        rotation: false,
    };
    if !request.include_force {
        for node in &mut primary_input.nodes {
            node.fx = 0.0;
            node.fy = 0.0;
            node.mz = 0.0;
        }
        for member in &mut primary_input.members {
            member.qx = 0.0;
            member.qy = 0.0;
            member.point_loads.clear();
        }
    }
    let mut actions = Vec::new();
    let mut used_support_nodes = HashSet::new();
    for release in &request.support_releases {
        let index = model
            .nodes
            .iter()
            .position(|node| node.id == release.node_id)
            .ok_or_else(|| format!("Не найдена опора {}", release.node_id))?;
        if !used_support_nodes.insert(index) {
            return Err(format!(
                "Опора {} указана для замены повторно",
                release.node_id
            ));
        }
        let original = &input.nodes[index];
        let directions = released_directions(
            original.support,
            original.normal_deg,
            release.primary_support,
            release.primary_normal_deg,
        )
        .map_err(|error| format!("опора {}: {error}", release.node_id))?;
        for (name, [fx, fy, mz]) in directions {
            actions.push(ReleasedAction {
                label: format!("{}: {name}", release.node_id),
                applied: vec![NodalAction {
                    node: index,
                    fx,
                    fy,
                    mz,
                }],
                support_node: Some(index),
                cut_rod: None,
            });
        }
        primary_input.nodes[index].support = release.primary_support;
        primary_input.nodes[index].normal_deg = release.primary_normal_deg;
    }
    for (cut_index, cut) in request.hinge_cuts.iter().enumerate() {
        let node = model
            .nodes
            .iter()
            .position(|candidate| candidate.id == cut.node_id)
            .ok_or_else(|| format!("Не найден шарнир {}", cut.node_id))?;
        if !model.is_internal_hinge_node(node) {
            return Err(format!(
                "Точка {} не является внутренним шарниром",
                cut.node_id
            ));
        }
        if used_support_nodes.contains(&node) {
            return Err(format!(
                "Одновременная замена опоры и разрез шарнира {} не поддерживаются",
                cut.node_id
            ));
        }
        let incident = primary_model
            .rods
            .iter()
            .enumerate()
            .filter(|(_, rod)| rod.start_node == node || rod.end_node == node)
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let selected = cut
            .separated_rods
            .iter()
            .map(|id| {
                model
                    .rods
                    .iter()
                    .position(|rod| rod.id == *id)
                    .ok_or_else(|| format!("Не найден стержень {id}"))
            })
            .collect::<Result<HashSet<_>, _>>()?;
        if selected.len() != cut.separated_rods.len() {
            return Err(format!(
                "Для разреза {} стержень выбран повторно",
                cut.node_id
            ));
        }
        if selected.is_empty() || selected.len() >= incident.len() {
            return Err(format!(
                "Для разреза {} выберите часть примыкающих стержней",
                cut.node_id
            ));
        }
        if selected.iter().any(|index| !incident.contains(index)) {
            return Err(format!(
                "К шарниру {} выбран непримыкающий стержень",
                cut.node_id
            ));
        }
        let clone_id = format!("{}·разрез{}", cut.node_id, cut_index + 1);
        let clone_index = primary_model.nodes.len();
        primary_model.nodes.push(Node {
            id: clone_id.clone(),
            position: model.nodes[node].position,
        });
        let mut duplicate = primary_input.nodes[node].clone();
        duplicate.id = clone_id;
        duplicate.support = SupportKind::Free;
        duplicate.fx = 0.0;
        duplicate.fy = 0.0;
        duplicate.mz = 0.0;
        primary_input.nodes.push(duplicate);
        // The split creates a second independent nodal rotation. One original
        // end release is therefore no longer needed: it represented exactly
        // this relative rotation before the node was duplicated.
        let selected_has_moment_connection = incident.iter().any(|index| {
            selected.contains(index)
                && !(primary_model.rods[*index].start_node == node
                    && primary_model.rods[*index].release_start_moment
                    || primary_model.rods[*index].end_node == node
                        && primary_model.rods[*index].release_end_moment)
        });
        let preferred_group_is_selected = !selected_has_moment_connection;
        let release_to_remove = incident
            .iter()
            .copied()
            .find(|index| {
                (selected.contains(index) == preferred_group_is_selected)
                    && (primary_model.rods[*index].start_node == node
                        && primary_model.rods[*index].release_start_moment
                        || primary_model.rods[*index].end_node == node
                            && primary_model.rods[*index].release_end_moment)
            })
            .or_else(|| {
                incident.iter().copied().find(|index| {
                    primary_model.rods[*index].start_node == node
                        && primary_model.rods[*index].release_start_moment
                        || primary_model.rods[*index].end_node == node
                            && primary_model.rods[*index].release_end_moment
                })
            })
            .ok_or_else(|| format!("Шарнир {} не имеет освобождённого конца", cut.node_id))?;
        for rod_index in selected {
            let rod = &mut primary_model.rods[rod_index];
            let member = &mut primary_input.members[rod_index];
            if rod.start_node == node {
                rod.start_node = clone_index;
                member.start_id = primary_model.nodes[clone_index].id.clone();
            } else {
                rod.end_node = clone_index;
                member.end_id = primary_model.nodes[clone_index].id.clone();
            }
        }
        let released_rod = &mut primary_model.rods[release_to_remove];
        if released_rod.start_node == node || released_rod.start_node == clone_index {
            released_rod.release_start_moment = false;
        } else {
            released_rod.release_end_moment = false;
        }
        for (name, [fx, fy, mz]) in [("X", [1.0, 0.0, 0.0]), ("Y", [0.0, 1.0, 0.0])] {
            actions.push(ReleasedAction {
                label: format!("{}: разрез {name}", cut.node_id),
                applied: vec![
                    NodalAction { node, fx, fy, mz },
                    NodalAction {
                        node: clone_index,
                        fx: -fx,
                        fy: -fy,
                        mz: -mz,
                    },
                ],
                support_node: None,
                cut_rod: None,
            });
        }
    }
    let mut cut_members = Vec::new();
    for rod_id in &request.member_cuts {
        let index = model
            .rods
            .iter()
            .position(|rod| rod.id == *rod_id)
            .ok_or_else(|| format!("Не найден стержень {rod_id} для разреза"))?;
        if cut_members.contains(&index) {
            return Err(format!("Стержень {rod_id} выбран для разреза повторно"));
        }
        let rod = &model.rods[index];
        if !(rod.release_start_moment && rod.release_end_moment) {
            return Err(format!(
                "Стержень {rod_id}: для замены парой осевых сил нужны шарниры на обоих концах"
            ));
        }
        let member = &input.members[index];
        if member.qx.abs() > 1e-12 || member.qy.abs() > 1e-12 || !member.point_loads.is_empty() {
            return Err(format!("Стержень {rod_id}: перед разрезом уберите нагрузки с его длины; силы задайте в узлах"));
        }
        let cut = &primary_model.rods[index];
        let start = primary_model.nodes[cut.start_node].position;
        let end = primary_model.nodes[cut.end_node].position;
        let length = (end.x - start.x).hypot(end.y - start.y);
        let (fx, fy) = ((end.x - start.x) / length, (end.y - start.y) / length);
        actions.push(ReleasedAction {
            label: format!("{rod_id}: разрез стержня"),
            applied: vec![
                NodalAction {
                    node: cut.start_node,
                    fx,
                    fy,
                    mz: 0.0,
                },
                NodalAction {
                    node: cut.end_node,
                    fx: -fx,
                    fy: -fy,
                    mz: 0.0,
                },
            ],
            support_node: None,
            cut_rod: Some(index),
        });
        cut_members.push(index);
    }
    let mut section_cuts = Vec::new();
    for (cut_index, cut) in request.section_cuts.iter().enumerate() {
        let index = model
            .rods
            .iter()
            .position(|rod| rod.id == cut.rod_id)
            .ok_or_else(|| format!("Не найден стержень {} для полного разреза", cut.rod_id))?;
        if cut_members.contains(&index)
            || section_cuts
                .iter()
                .any(|existing: &SectionCutResult| existing.rod_index == index)
        {
            return Err(format!(
                "Стержень {} выбран для разреза повторно",
                cut.rod_id
            ));
        }
        if !cut.position.is_finite() || !(0.0..1.0).contains(&cut.position) || cut.position == 0.0 {
            return Err(format!(
                "Стержень {}: положение разреза должно быть между 0 и 1",
                cut.rod_id
            ));
        }
        if input.members[index]
            .point_loads
            .iter()
            .any(|load| (load.xi - cut.position).abs() <= 1e-9)
        {
            return Err(format!("Стержень {}: сечение разреза совпадает с сосредоточенной нагрузкой; сместите разрез", cut.rod_id));
        }
        let original = primary_model.rods[index].clone();
        let original_member = primary_input.members[index].clone();
        let a = primary_model.nodes[original.start_node].position;
        let b = primary_model.nodes[original.end_node].position;
        let position = crate::Point {
            x: a.x + cut.position * (b.x - a.x),
            y: a.y + cut.position * (b.y - a.y),
        };
        let left_id = format!("{}·L{}", cut.rod_id, cut_index + 1);
        let right_id = format!("{}·R{}", cut.rod_id, cut_index + 1);
        let left_node_id = format!("{}·сечение{}L", cut.rod_id, cut_index + 1);
        let right_node_id = format!("{}·сечение{}R", cut.rod_id, cut_index + 1);
        if [left_id.as_str(), right_id.as_str()]
            .iter()
            .any(|id| primary_model.rods.iter().any(|rod| rod.id == *id))
            || [left_node_id.as_str(), right_node_id.as_str()]
                .iter()
                .any(|id| primary_model.nodes.iter().any(|node| node.id == *id))
        {
            return Err(format!(
                "Стержень {}: служебные имена разреза уже заняты",
                cut.rod_id
            ));
        }
        let left_node = primary_model.nodes.len();
        let right_node = left_node + 1;
        for id in [&left_node_id, &right_node_id] {
            primary_model.nodes.push(Node {
                id: id.clone(),
                position,
            });
            let mut node = primary_input.nodes[original.start_node].clone();
            node.id = id.clone();
            node.support = SupportKind::Free;
            node.fx = 0.0;
            node.fy = 0.0;
            node.mz = 0.0;
            primary_input.nodes.push(node);
        }
        let mut left = original.clone();
        left.id = left_id.clone();
        left.end_node = left_node;
        left.release_end_moment = false;
        let mut right = original;
        right.id = right_id.clone();
        right.start_node = right_node;
        right.release_start_moment = false;
        let mut left_member = original_member.clone();
        left_member.id = left_id;
        left_member.end_id = left_node_id;
        left_member.point_loads = original_member
            .point_loads
            .iter()
            .filter(|load| load.xi < cut.position)
            .cloned()
            .map(|mut load| {
                load.xi /= cut.position;
                load
            })
            .collect();
        let mut right_member = original_member.clone();
        right_member.id = right_id;
        right_member.start_id = right_node_id;
        right_member.point_loads = original_member
            .point_loads
            .iter()
            .filter(|load| load.xi > cut.position)
            .cloned()
            .map(|mut load| {
                load.xi = (load.xi - cut.position) / (1.0 - cut.position);
                load
            })
            .collect();
        let right_rod = primary_model.rods.len();
        primary_model.rods[index] = left;
        primary_model.rods.push(right);
        primary_input.members[index] = left_member;
        primary_input.members.push(right_member);
        for (name, [fx, fy, mz]) in [
            ("X", [1.0, 0.0, 0.0]),
            ("Y", [0.0, 1.0, 0.0]),
            ("M", [0.0, 0.0, 1.0]),
        ] {
            actions.push(ReleasedAction {
                label: format!("{}: сечение {} {name}", cut.rod_id, cut.position),
                applied: vec![
                    NodalAction {
                        node: left_node,
                        fx,
                        fy,
                        mz,
                    },
                    NodalAction {
                        node: right_node,
                        fx: -fx,
                        fy: -fy,
                        mz: -mz,
                    },
                ],
                support_node: None,
                cut_rod: None,
            });
        }
        section_cuts.push(SectionCutResult {
            rod_index: index,
            position: cut.position,
            left_rod: index,
            right_rod,
            left_node,
            right_node,
        });
    }
    // As in pre-1.0.0, number removed axial members before support releases.
    actions.rotate_right(cut_members.len() + 3 * section_cuts.len());
    if actions.len() as isize != redundancy {
        return Err(format!(
            "Выбрано {} заменяющих сил, а лишних связей {redundancy}. Измените основную систему",
            actions.len()
        ));
    }
    let remaining = redundancy_count(&primary_model, &primary_input)? - cut_members.len() as isize;
    if remaining != 0 {
        return Err(format!(
            "Основная система не является статически определимой: число лишних связей {remaining}"
        ));
    }
    // The rank test is performed by the FEM solve, not inferred from the count.
    let solve_primary = |case: &FemProject| {
        if !cut_members.is_empty() {
            case.solve_primary_without_members(&primary_model, &cut_members)
        } else if request.hinge_cuts.is_empty() && section_cuts.is_empty() {
            case.solve_for_force_method(&primary_model)
        } else {
            case.solve_primary_temporary(&primary_model)
        }
        .map(|result| result.actual)
    };
    let primary_actual = solve_primary(&primary_input)
        .map_err(|error| format!("Основная система неустойчива или некорректна: {error}"))?;
    let mut unit_cases = Vec::with_capacity(actions.len());
    for action in &actions {
        let mut case = primary_input.clone();
        for node in &mut case.nodes {
            node.fx = 0.0;
            node.fy = 0.0;
            node.mz = 0.0;
        }
        for member in &mut case.members {
            member.qx = 0.0;
            member.qy = 0.0;
            member.point_loads.clear();
        }
        for load in &action.applied {
            case.nodes[load.node].fx += load.fx;
            case.nodes[load.node].fy += load.fy;
            case.nodes[load.node].mz += load.mz;
        }
        unit_cases.push(solve_primary(&case).map_err(|error| {
            format!("Единичная система {} не рассчитана: {error}", action.label)
        })?);
    }
    let symmetry = request
        .check_symmetry
        .then(|| check_symmetry_selected(model, input, request, expansion));
    let (stiffness_model, stiffness_input) = if section_cuts.is_empty() {
        (model, input)
    } else {
        (&primary_model, &primary_input)
    };
    let stiffness = stiffnesses(
        stiffness_model,
        stiffness_input,
        request.include_axial,
        &cut_members,
    )?;
    let numeric_ei = stiffness_model
        .rods
        .iter()
        .enumerate()
        .filter(|(index, _)| !cut_members.contains(index))
        .all(|(index, _)| {
            effective_ei(stiffness_model, stiffness_input, index).is_ok_and(|(_, numeric)| numeric)
        });
    let shared_symbolic_e = stiffness_model
        .rods
        .iter()
        .enumerate()
        .filter(|(index, _)| !cut_members.contains(index))
        .all(|(_, rod)| {
            rod.stiffness_preset_id.is_some_and(|id| {
                stiffness_model
                    .stiffness_presets
                    .iter()
                    .any(|preset| preset.id == id && !preset.e.numeric)
            })
        });
    let full_analytical = stiffness_model
        .rods
        .iter()
        .enumerate()
        .filter(|(index, _)| !cut_members.contains(index))
        .all(|(_, rod)| {
            rod.stiffness_preset_id.is_some_and(|id| {
                stiffness_model
                    .stiffness_presets
                    .iter()
                    .any(|preset| preset.id == id && preset.all_analytical)
            })
        });
    let flexibility_scale = if request.educational_rounding
        && (numeric_ei || (shared_symbolic_e && !full_analytical))
    {
        stiffness
            .iter()
            .flatten()
            .map(|(ei, _)| *ei)
            .fold(f64::INFINITY, f64::min)
    } else {
        1.0
    };
    let cases = std::iter::once(&primary_actual)
        .chain(unit_cases.iter())
        .collect::<Vec<_>>();
    let count = actions.len();
    let mut raw_matrix = vec![vec![0.0; count]; count];
    let mut raw_free_terms = vec![0.0; count];
    let mut terms = vec![vec![Vec::new(); count + 1]; count];
    for row in 0..count {
        for column in 0..=count {
            let other = if column == count { 0 } else { column + 1 };
            let mut sum = 0.0;
            for (rod, rigidity) in stiffness.iter().enumerate() {
                let Some(&(ei, ea)) = rigidity.as_ref() else {
                    continue;
                };
                let left = PiecewiseMemberForces::from_member(&cases[row + 1].members[rod])?;
                let right = PiecewiseMemberForces::from_member(&cases[other].members[rod])?;
                let bending_parts = left.integrate_product_parts(
                    &right,
                    ForceQuantity::Moment,
                    ForceQuantity::Moment,
                )?;
                let axial_parts = if ea.is_some() {
                    Some(left.integrate_product_parts(
                        &right,
                        ForceQuantity::Normal,
                        ForceQuantity::Normal,
                    )?)
                } else {
                    None
                };
                if axial_parts
                    .as_ref()
                    .is_some_and(|parts| parts.len() != bending_parts.len())
                {
                    return Err("Границы участков M и N не совпадают".into());
                }
                let parts = bending_parts
                    .iter()
                    .enumerate()
                    .map(|(index, part)| {
                        let bending = part.value / ei;
                        let axial = axial_parts
                            .as_ref()
                            .zip(ea)
                            .map_or(0.0, |(parts, ea)| parts[index].value / ea);
                        FlexibilityPart {
                            start: part.start,
                            end: part.end,
                            bending,
                            axial,
                            total: bending + axial,
                        }
                    })
                    .collect::<Vec<_>>();
                let bending = parts.iter().map(|part| part.bending).sum::<f64>();
                let axial = parts.iter().map(|part| part.axial).sum::<f64>();
                let term = FlexibilityTerm {
                    rod_id: stiffness_model.rods[rod].id.clone(),
                    parts,
                    bending,
                    axial,
                    total: bending + axial,
                };
                sum += term.total;
                terms[row][column].push(term);
            }
            if column == count {
                raw_free_terms[row] = sum;
            } else {
                raw_matrix[row][column] = sum;
            }
        }
    }
    let raw_force_terms = raw_free_terms.clone();
    let thermal_terms = if request.include_thermal {
        unit_cases
            .iter()
            .zip(&actions)
            .map(|(case, action)| {
                thermal_force_terms(&primary_model, case, action, &cut_members, expansion)
            })
            .collect::<Result<Vec<_>, _>>()?
    } else {
        vec![Vec::new(); count]
    };
    let kinematic_terms = if request.include_kinematic {
        unit_cases
            .iter()
            .zip(&actions)
            .map(|(case, action)| kinematic_force_terms(model, case, action))
            .collect::<Vec<_>>()
    } else {
        vec![Vec::new(); count]
    };
    let raw_thermal_terms = thermal_terms
        .iter()
        .map(|row| {
            row.iter()
                .filter(|term| !term.symbolic_alpha)
                .map(|term| term.contribution)
                .sum()
        })
        .collect::<Vec<f64>>();
    let raw_symbolic_thermal_terms = thermal_terms
        .iter()
        .map(|row| {
            row.iter()
                .filter(|term| term.symbolic_alpha)
                .map(|term| term.contribution)
                .sum()
        })
        .collect::<Vec<f64>>();
    let raw_kinematic_terms = kinematic_terms
        .iter()
        .map(|row| row.iter().map(|term| term.contribution).sum())
        .collect::<Vec<f64>>();
    let thermal_pieces = thermal_terms
        .iter()
        .map(|row| {
            row.iter()
                .filter(|term| !term.symbolic_alpha)
                .map(|term| term.contribution)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let symbolic_pieces = thermal_terms
        .iter()
        .map(|row| {
            row.iter()
                .filter(|term| term.symbolic_alpha)
                .map(|term| term.contribution)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let kinematic_pieces = kinematic_terms
        .iter()
        .map(|row| row.iter().map(|term| term.contribution).collect::<Vec<_>>())
        .collect::<Vec<_>>();
    let symbolic_ei = stiffness_model
        .rods
        .iter()
        .enumerate()
        .filter(|(index, _)| !cut_members.contains(index))
        .all(|(index, _)| {
            effective_ei(stiffness_model, stiffness_input, index).is_ok_and(|(_, numeric)| !numeric)
        });
    let symbolic_ei_base = if !symbolic_ei {
        String::new()
    } else if full_analytical {
        "E₀I₀".into()
    } else if shared_symbolic_e {
        "E₀".into()
    } else {
        "EI₀".into()
    };
    let mut matrix = raw_matrix.clone();
    let mut free_terms = raw_force_terms.clone();
    if request.educational_rounding {
        for row in 0..count {
            for col in 0..=count {
                let mut sum = 0.0;
                for term in &mut terms[row][col] {
                    round_flexibility_term(term, flexibility_scale);
                    sum = round2(sum + term.total);
                }
                if col == count {
                    free_terms[row] = sum;
                } else {
                    matrix[row][col] = sum;
                }
            }
        }
    }
    let force_redundants = solve_canonical(&matrix, &free_terms, request.educational_rounding)?;
    let (thermal_redundants, thermal_rhs_scale, recorded_thermal_terms) = solve_effect_channel(
        &matrix,
        &raw_thermal_terms,
        &thermal_pieces,
        request.educational_rounding,
        flexibility_scale,
    )?;
    let (kinematic_redundants, kinematic_rhs_scale, recorded_kinematic_terms) =
        solve_effect_channel(
            &matrix,
            &raw_kinematic_terms,
            &kinematic_pieces,
            request.educational_rounding,
            flexibility_scale,
        )?;
    let (symbolic_redundants, symbolic_rhs_scale, recorded_symbolic_thermal_terms) =
        solve_effect_channel(
            &matrix,
            &raw_symbolic_thermal_terms,
            &symbolic_pieces,
            request.educational_rounding,
            flexibility_scale,
        )?;
    let stiffness_redundants = if symbolic_ei {
        thermal_redundants
            .iter()
            .zip(&kinematic_redundants)
            .map(|(thermal, kinematic)| thermal + kinematic)
            .collect::<Vec<_>>()
    } else {
        vec![0.0; count]
    };
    let has_numeric_effect = raw_thermal_terms
        .iter()
        .chain(&raw_kinematic_terms)
        .any(|value| *value != 0.0);
    let (redundants, canonical_rhs_scale, canonical_free_terms) =
        if symbolic_ei || !has_numeric_effect {
            (force_redundants, 1.0, free_terms.clone())
        } else {
            let combined = (0..count)
                .map(|row| {
                    (if request.educational_rounding {
                        free_terms[row] / flexibility_scale
                    } else {
                        raw_force_terms[row]
                    }) + raw_thermal_terms[row]
                        + raw_kinematic_terms[row]
                })
                .collect::<Vec<_>>();
            let pieces = (0..count)
                .map(|row| {
                    let mut row_pieces = vec![if request.educational_rounding {
                        free_terms[row] / flexibility_scale
                    } else {
                        raw_force_terms[row]
                    }];
                    row_pieces.extend(&thermal_pieces[row]);
                    row_pieces.extend(&kinematic_pieces[row]);
                    row_pieces
                })
                .collect::<Vec<_>>();
            solve_effect_channel(
                &matrix,
                &combined,
                &pieces,
                request.educational_rounding,
                flexibility_scale,
            )?
        };
    if !symbolic_ei && has_numeric_effect {
        for row in 0..count {
            raw_free_terms[row] += raw_thermal_terms[row] + raw_kinematic_terms[row];
        }
        free_terms[..count].copy_from_slice(&canonical_free_terms[..count]);
    }
    let mut final_case = combine_cases(&primary_actual, &unit_cases, &redundants)?;
    let coefficient_case = |values: &[f64]| -> Result<Option<LoadCaseResult>, String> {
        if values.iter().all(|value| *value == 0.0) {
            return Ok(None);
        }
        let mut zero = primary_actual.clone();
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
        Ok(Some(combine_cases(&zero, &unit_cases, values)?))
    };
    let mut symbolic_case = coefficient_case(&symbolic_redundants)?;
    let mut stiffness_case = coefficient_case(&stiffness_redundants)?;
    restore_released(&mut final_case, &actions, &redundants);
    if let Some(case) = &mut symbolic_case {
        restore_released(case, &actions, &symbolic_redundants);
    }
    if let Some(case) = &mut stiffness_case {
        restore_released(case, &actions, &stiffness_redundants);
    }
    let equations = (0..count)
        .map(|row| {
            let residual = raw_free_terms[row]
                + raw_matrix[row]
                    .iter()
                    .zip(&redundants)
                    .map(|(coefficient, redundant)| coefficient * redundant)
                    .sum::<f64>();
            CanonicalEquation {
                coefficients: matrix[row].clone(),
                free_term: free_terms[row],
                result: redundants[row],
                residual,
            }
        })
        .collect::<Vec<_>>();
    let reciprocity_error = (0..count)
        .flat_map(|i| (i + 1..count).map(move |j| (i, j)))
        .map(|(i, j)| (raw_matrix[i][j] - raw_matrix[j][i]).abs())
        .fold(0.0, f64::max);
    let compatibility_error = equations
        .iter()
        .map(|equation| equation.residual.abs())
        .chain(
            (0..count)
                .map(|row| {
                    raw_symbolic_thermal_terms[row]
                        + raw_matrix[row]
                            .iter()
                            .zip(&symbolic_redundants)
                            .map(|(delta, x)| delta * x)
                            .sum::<f64>()
                })
                .map(f64::abs),
        )
        .chain(
            (0..count)
                .map(|row| {
                    if symbolic_ei {
                        raw_thermal_terms[row]
                            + raw_kinematic_terms[row]
                            + raw_matrix[row]
                                .iter()
                                .zip(&stiffness_redundants)
                                .map(|(delta, x)| delta * x)
                                .sum::<f64>()
                    } else {
                        0.0
                    }
                })
                .map(f64::abs),
        )
        .fold(0.0, f64::max);
    let mut equilibrium_input = input.clone();
    if !request.include_force {
        for node in &mut equilibrium_input.nodes {
            node.fx = 0.0;
            node.fy = 0.0;
            node.mz = 0.0;
        }
        for member in &mut equilibrium_input.members {
            member.qx = 0.0;
            member.qy = 0.0;
            member.point_loads.clear();
        }
    }
    let [force_balance_x, force_balance_y, moment_balance] =
        global_equilibrium(model, &equilibrium_input, &final_case);
    let mut zero_input = equilibrium_input.clone();
    for node in &mut zero_input.nodes {
        node.fx = 0.0;
        node.fy = 0.0;
        node.mz = 0.0;
    }
    for member in &mut zero_input.members {
        member.qx = 0.0;
        member.qy = 0.0;
        member.point_loads.clear();
    }
    let stiffness_balance = stiffness_case
        .as_ref()
        .map(|case| global_equilibrium(model, &zero_input, case));
    let symbolic_balance = symbolic_case
        .as_ref()
        .map(|case| global_equilibrium(model, &zero_input, case));
    Ok(ForceMethodResult {
        primary_model,
        primary_input,
        actions,
        cut_members,
        section_cuts,
        primary_actual,
        unit_cases,
        raw_matrix,
        raw_free_terms,
        raw_force_terms,
        raw_thermal_terms,
        raw_kinematic_terms,
        raw_symbolic_thermal_terms,
        recorded_thermal_terms,
        recorded_kinematic_terms,
        recorded_symbolic_thermal_terms,
        thermal_terms,
        kinematic_terms,
        symbolic_redundants,
        thermal_redundants,
        kinematic_redundants,
        symbolic_case,
        stiffness_redundants,
        stiffness_case,
        thermal_rhs_scale,
        kinematic_rhs_scale,
        symbolic_rhs_scale,
        canonical_rhs_scale,
        terms,
        equations,
        redundants,
        final_case,
        original_redundancy: redundancy as usize,
        symmetry,
        used_axial: request.include_axial,
        included_force: request.include_force,
        included_thermal: request.include_thermal,
        included_kinematic: request.include_kinematic,
        symbolic_ei,
        symbolic_ei_base,
        educational_rounding: request.educational_rounding,
        flexibility_scale,
        checks: ForceMethodChecks {
            reciprocity_error,
            compatibility_error,
            force_balance_x,
            force_balance_y,
            moment_balance,
            stiffness_balance,
            symbolic_balance,
        },
    })
}

fn restore_released(case: &mut LoadCaseResult, actions: &[ReleasedAction], values: &[f64]) {
    for (action, redundant) in actions.iter().zip(values) {
        if let Some(rod) = action.cut_rod {
            case.members[rod].end_forces = [-redundant, 0.0, 0.0, *redundant, 0.0, 0.0];
        }
        if let Some(node) = action.support_node {
            for force in &action.applied {
                case.reactions[node][0] += redundant * force.fx;
                case.reactions[node][1] += redundant * force.fy;
                case.reactions[node][2] += redundant * force.mz;
            }
        }
    }
}

fn global_equilibrium(
    model: &StructuralModel,
    input: &FemProject,
    result: &LoadCaseResult,
) -> [f64; 3] {
    let mut totals = [0.0; 3];
    let mut add = |x: f64, y: f64, fx: f64, fy: f64, mz: f64| {
        totals[0] += fx;
        totals[1] += fy;
        totals[2] += x * fy - y * fx + mz;
    };
    for (index, node) in model.nodes.iter().enumerate() {
        let load = &input.nodes[index];
        add(node.position.x, node.position.y, load.fx, load.fy, load.mz);
        let reaction = result.reactions[index];
        add(
            node.position.x,
            node.position.y,
            reaction[0],
            reaction[1],
            reaction[2],
        );
    }
    for (rod, member) in model.rods.iter().zip(&input.members) {
        let start = model.nodes[rod.start_node].position;
        let end = model.nodes[rod.end_node].position;
        let length = (end.x - start.x).hypot(end.y - start.y);
        add(
            (start.x + end.x) / 2.0,
            (start.y + end.y) / 2.0,
            member.qx * length,
            member.qy * length,
            0.0,
        );
        for point in &member.point_loads {
            add(
                start.x + point.xi * (end.x - start.x),
                start.y + point.xi * (end.y - start.y),
                point.fx,
                point.fy,
                point.mz,
            );
        }
    }
    totals
}

fn support_rank(kind: SupportKind) -> usize {
    match kind {
        SupportKind::Free => 0,
        SupportKind::Roller => 1,
        SupportKind::Pin | SupportKind::Guided => 2,
        SupportKind::Fixed => 3,
    }
}

fn released_directions(
    old: SupportKind,
    old_angle: f64,
    new: SupportKind,
    new_angle: f64,
) -> Result<Vec<(&'static str, [f64; 3])>, String> {
    if !old_angle.is_finite() || !new_angle.is_finite() {
        return Err("угол нормали должен быть конечным".into());
    }
    let normal = |angle: f64| {
        let radians = angle.to_radians();
        [radians.cos(), radians.sin(), 0.0]
    };
    let tangent = |angle: f64| {
        let radians = angle.to_radians();
        [-radians.sin(), radians.cos(), 0.0]
    };
    let x = ("X", [1.0, 0.0, 0.0]);
    let y = ("Y", [0.0, 1.0, 0.0]);
    let moment = ("M", [0.0, 0.0, 1.0]);
    let normal_old = ("N", normal(old_angle));
    let tangent_new = ("T", tangent(new_angle));
    let matching_normal = {
        let old = normal(old_angle);
        let new = normal(new_angle);
        (old[0] * new[1] - old[1] * new[0]).abs() < 1e-10
    };
    match (old, new) {
        (SupportKind::Fixed, SupportKind::Pin) => Ok(vec![moment]),
        (SupportKind::Fixed, SupportKind::Roller) => Ok(vec![tangent_new, moment]),
        (SupportKind::Fixed, SupportKind::Guided) => Ok(vec![tangent_new]),
        (SupportKind::Fixed, SupportKind::Free) => Ok(vec![x, y, moment]),
        (SupportKind::Pin, SupportKind::Roller) => Ok(vec![tangent_new]),
        (SupportKind::Pin, SupportKind::Free) => Ok(vec![x, y]),
        (SupportKind::Roller, SupportKind::Free) => Ok(vec![normal_old]),
        (SupportKind::Guided, SupportKind::Free) => Ok(vec![normal_old, moment]),
        (SupportKind::Guided, SupportKind::Roller) if matching_normal => Ok(vec![moment]),
        _ => Err("новая опора должна только освобождать существующие связи".into()),
    }
}

type MemberStiffness = Option<(f64, Option<f64>)>;

/// Общий источник EI для метода сил, МКЭ и отчёта.
pub(crate) fn effective_ei(
    model: &StructuralModel,
    input: &FemProject,
    index: usize,
) -> Result<(f64, bool), String> {
    model.effective_member_ei(&model.rods[index], input.members[index].ei)
}

pub(crate) fn effective_ea(
    model: &StructuralModel,
    input: &FemProject,
    index: usize,
) -> Result<(f64, bool), String> {
    model.effective_member_ea(&model.rods[index], input.members[index].ea)
}

fn stiffnesses(
    model: &StructuralModel,
    input: &FemProject,
    include_axial: bool,
    cut_members: &[usize],
) -> Result<Vec<MemberStiffness>, String> {
    let values = model
        .rods
        .iter()
        .zip(&input.members)
        .enumerate()
        .map(|(index, _)| {
            if cut_members.contains(&index) {
                Ok(None)
            } else {
                effective_ei(model, input, index).map(Some)
            }
        })
        .collect::<Result<Vec<_>, String>>()?;
    let all_numeric_ei = values.iter().flatten().all(|(_, numeric)| *numeric);
    let all_symbolic_ei = values.iter().flatten().all(|(_, numeric)| !*numeric);
    let all_new_symbolic = model
        .rods
        .iter()
        .enumerate()
        .filter(|(index, _)| !cut_members.contains(index))
        .all(|(_, rod)| {
            rod.stiffness_preset_id.is_some_and(|id| {
                model
                    .stiffness_presets
                    .iter()
                    .any(|preset| preset.id == id && !preset.e.numeric)
            })
        });
    let all_legacy_symbolic = model
        .rods
        .iter()
        .enumerate()
        .filter(|(index, _)| !cut_members.contains(index))
        .all(|(_, rod)| rod.stiffness_preset_id.is_none());
    let analytical_all_count = model
        .rods
        .iter()
        .enumerate()
        .filter(|(index, rod)| {
            !cut_members.contains(index)
                && rod.stiffness_preset_id.is_some_and(|id| {
                    model
                        .stiffness_presets
                        .iter()
                        .any(|preset| preset.id == id && preset.all_analytical)
                })
        })
        .count();
    if analytical_all_count > 0 {
        if analytical_all_count != values.iter().flatten().count() {
            return Err("Нельзя смешивать аналитические E₀A₀I₀ с другими базами жёсткости".into());
        }
        if include_axial {
            return Err("Осевой вклад N·n/EA требует известного отношения A₀/I₀; отключите осевой вклад или задайте E, A и I численно".into());
        }
    }
    if !all_numeric_ei && !all_symbolic_ei {
        return Err(
            "Для метода сил задайте EI всех стержней численно либо все EI как общий символ".into(),
        );
    }
    if all_symbolic_ei && !all_new_symbolic && !all_legacy_symbolic {
        return Err(
            "Нельзя смешивать аналитические E₀ и EI₀ без численного отношения между ними".into(),
        );
    }
    if include_axial && !all_numeric_ei && !all_new_symbolic {
        return Err("Осевой вклад N·n/EA требует численных EI всех стержней: при символическом EI неизвестно отношение EA/EI".into());
    }
    model
        .rods
        .iter()
        .enumerate()
        .zip(values)
        .map(|((index, _), value)| {
            let Some((ei, _)) = value else {
                return Ok(None);
            };
            let ea = if include_axial {
                let (ea, numeric) = effective_ea(model, input, index)?;
                if ea <= 0.0 || (!numeric && !all_new_symbolic) {
                    return Err(format!("стержень {}: для осевого вклада задайте EA численно или общий аналитический E₀", model.rods[index].id));
                }
                Some(ea)
            } else {
                None
            };
            Ok(Some((ei, ea)))
        })
        .collect()
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn solve_effect_channel(
    matrix: &[Vec<f64>],
    raw_terms: &[f64],
    pieces: &[Vec<f64>],
    educational: bool,
    flexibility_scale: f64,
) -> Result<(Vec<f64>, f64, Vec<f64>), String> {
    if raw_terms.iter().all(|value| *value == 0.0) {
        return Ok((vec![0.0; raw_terms.len()], 1.0, vec![0.0; raw_terms.len()]));
    }
    let scaled = raw_terms
        .iter()
        .map(|value| value * if educational { flexibility_scale } else { 1.0 })
        .collect::<Vec<_>>();
    let preliminary = solve_canonical(matrix, &scaled, false)?;
    let max_unknown = preliminary
        .iter()
        .map(|value| value.abs())
        .fold(0.0, f64::max);
    let rhs_scale = if educational && max_unknown > 0.0 && max_unknown < 10.0 {
        10_f64.powf((10.0 / max_unknown).log10().ceil().clamp(0.0, 24.0))
    } else {
        1.0
    };
    let free = scaled
        .iter()
        .enumerate()
        .map(|(row, value)| {
            if educational {
                pieces[row].iter().fold(0.0, |sum, piece| {
                    round2(sum + round2(piece * flexibility_scale * rhs_scale))
                })
            } else {
                value * rhs_scale
            }
        })
        .collect::<Vec<_>>();
    let mut result = solve_canonical(matrix, &free, educational)?;
    for value in &mut result {
        *value /= rhs_scale;
    }
    Ok((result, rhs_scale, free))
}

fn thermal_force_terms(
    model: &StructuralModel,
    case: &LoadCaseResult,
    action: &ReleasedAction,
    cut_members: &[usize],
    expansion: ThermalExpansion,
) -> Result<Vec<ThermalForceTerm>, String> {
    let mut terms = Vec::new();
    for (index, rod) in model.rods.iter().enumerate() {
        let Some(temperature) = rod.temperature else {
            continue;
        };
        if temperature.upper_or_left.abs() <= 1e-12 && temperature.lower_or_right.abs() <= 1e-12 {
            continue;
        }
        let start = model.nodes[rod.start_node].position;
        let end = model.nodes[rod.end_node].position;
        let dx = end.x - start.x;
        let dy = end.y - start.y;
        let removed_member = cut_members.contains(&index);
        let (moment_area, normal_area) = if removed_member {
            if action.cut_rod != Some(index) {
                continue;
            }
            // The removed two-hinge member has no mechanical elongation in
            // this primary system. Its free thermal elongation enters the
            // compatibility equation for its own axial replacement action.
            (0.0, dx.hypot(dy))
        } else {
            let diagram = PiecewiseMemberForces::from_member(&case.members[index])?;
            // The heated fibre is specified in physical upper/left coordinates.
            // A FEM moment changes sign when the member endpoints are reversed.
            let physical_axis_sign = if dx.abs() >= dy.abs() {
                dx.signum()
            } else {
                dy.signum()
            };
            (
                diagram.integrate_quantity(ForceQuantity::Moment) * physical_axis_sign,
                diagram.integrate_quantity(ForceQuantity::Normal),
            )
        };
        let bending = temperature.hotter_side_sign() * temperature.difference()
            / rod.section_height
            * moment_area;
        let axial = temperature.mean() * normal_area;
        let alpha = model.thermal_value(rod, expansion)?;
        let coefficient = if alpha.numeric {
            (bending + axial)
                * alpha
                    .numeric_value()
                    .ok_or("Численный коэффициент α некорректен")?
        } else {
            (bending + axial) * alpha.symbolic_factor
        };
        terms.push(ThermalForceTerm {
            rod_id: rod.id.clone(),
            removed_member,
            upper_or_left: temperature.upper_or_left,
            lower_or_right: temperature.lower_or_right,
            section_height: rod.section_height,
            moment_area,
            normal_area,
            bending,
            axial,
            contribution: coefficient,
            symbolic_alpha: !alpha.numeric,
        });
    }
    Ok(terms)
}

fn kinematic_force_terms(
    model: &StructuralModel,
    case: &LoadCaseResult,
    action: &ReleasedAction,
) -> Vec<KinematicForceTerm> {
    model
        .supports
        .iter()
        .filter(|support| support.displacement.abs() > 1e-12)
        .map(|support| {
            let angle = support.normal_deg.to_radians();
            let project = |values: [f64; 3]| match support.direction {
                SupportDirection::Horizontal => values[0],
                SupportDirection::Vertical => values[1],
                SupportDirection::Rotation => values[2],
                SupportDirection::Normal => values[0] * angle.cos() + values[1] * angle.sin(),
            };
            let reaction = project(case.reactions[support.node]);
            // A released restraint is absent from the primary FEM result. Its
            // generalized reaction is the chosen replacement unit action.
            let applied = if action.support_node == Some(support.node) {
                action
                    .applied
                    .iter()
                    .filter(|force| force.node == support.node)
                    .map(|force| project([force.fx, force.fy, force.mz]))
                    .sum::<f64>()
            } else {
                0.0
            };
            let unit_reaction = reaction + applied;
            KinematicForceTerm {
                node_id: model.nodes[support.node].id.clone(),
                direction: support.direction,
                normal_deg: support.normal_deg,
                displacement: support.displacement,
                unit_reaction,
                contribution: -unit_reaction * support.displacement,
            }
        })
        .collect()
}

fn round_flexibility_term(term: &mut FlexibilityTerm, scale: f64) {
    term.bending = 0.0;
    term.axial = 0.0;
    term.total = 0.0;
    for part in &mut term.parts {
        part.bending = round2(part.bending * scale);
        part.axial = round2(part.axial * scale);
        part.total = round2(part.bending + part.axial);
        term.bending = round2(term.bending + part.bending);
        term.axial = round2(term.axial + part.axial);
        term.total = round2(term.total + part.total);
    }
}

fn solve_canonical(
    matrix: &[Vec<f64>],
    free: &[f64],
    round_steps: bool,
) -> Result<Vec<f64>, String> {
    let n = free.len();
    let mut a = matrix.to_vec();
    let mut b = free.iter().map(|value| -value).collect::<Vec<_>>();
    let scale = a
        .iter()
        .flat_map(|row| row.iter())
        .map(|value| value.abs())
        .fold(0.0, f64::max);
    if !scale.is_finite() || scale <= 0.0 {
        return Err("Матрица податливости вырожденна: проверьте основную систему и EI".into());
    }
    for pivot_col in 0..n {
        let pivot_row = (pivot_col..n)
            .max_by(|&left, &right| {
                a[left][pivot_col]
                    .abs()
                    .total_cmp(&a[right][pivot_col].abs())
            })
            .ok_or("Не найдена строка канонической системы")?;
        if a[pivot_row][pivot_col].abs() <= scale * 1e-10 {
            return Err("Матрица податливости вырожденна: выбранные освобождения зависимы".into());
        }
        a.swap(pivot_row, pivot_col);
        b.swap(pivot_row, pivot_col);
        let pivot_values = a[pivot_col].clone();
        for row in pivot_col + 1..n {
            let mut factor = a[row][pivot_col] / a[pivot_col][pivot_col];
            if round_steps {
                factor = round2(factor);
            }
            a[row][pivot_col] = 0.0;
            for (current, pivot) in a[row].iter_mut().zip(&pivot_values).skip(pivot_col + 1) {
                let mut product = factor * pivot;
                if round_steps {
                    product = round2(product);
                }
                *current -= product;
                if round_steps {
                    *current = round2(*current);
                }
            }
            let mut product = factor * b[pivot_col];
            if round_steps {
                product = round2(product);
            }
            b[row] -= product;
            if round_steps {
                b[row] = round2(b[row]);
            }
        }
    }
    let mut result = vec![0.0; n];
    for row in (0..n).rev() {
        let mut rhs = b[row];
        for column in row + 1..n {
            let mut product = a[row][column] * result[column];
            if round_steps {
                product = round2(product);
            }
            rhs -= product;
            if round_steps {
                rhs = round2(rhs);
            }
        }
        if a[row][row].abs() <= scale * 1e-10 {
            return Err("После округления каноническая система вырожденна".into());
        }
        result[row] = rhs / a[row][row];
        if round_steps {
            result[row] = round2(result[row]);
        }
    }
    Ok(result)
}

pub(crate) fn combine_cases(
    actual: &LoadCaseResult,
    unit_cases: &[LoadCaseResult],
    redundants: &[f64],
) -> Result<LoadCaseResult, String> {
    let mut result = actual.clone();
    for (unit, redundant) in unit_cases.iter().zip(redundants) {
        if unit.members.len() != result.members.len()
            || unit.reactions.len() != result.reactions.len()
        {
            return Err("Единичная система имеет другую геометрию".into());
        }
        for (left, right) in result.members.iter_mut().zip(&unit.members) {
            for index in 0..6 {
                left.end_forces[index] += redundant * right.end_forces[index];
            }
        }
        for (left, right) in result.reactions.iter_mut().zip(&unit.reactions) {
            for index in 0..3 {
                left[index] += redundant * right[index];
            }
        }
        for (left, right) in result.displacements.iter_mut().zip(&unit.displacements) {
            for index in 0..3 {
                left[index] += redundant * right[index];
            }
        }
    }
    Ok(result)
}

fn check_symmetry(
    model: &StructuralModel,
    input: &FemProject,
    include_axial: bool,
) -> SymmetryCheck {
    let min_x = model
        .nodes
        .iter()
        .map(|node| node.position.x)
        .fold(f64::INFINITY, f64::min);
    let max_x = model
        .nodes
        .iter()
        .map(|node| node.position.x)
        .fold(f64::NEG_INFINITY, f64::max);
    let axis = (min_x + max_x) / 2.0;
    let mirrored_node = |index: usize| {
        let original = model.nodes[index].position;
        model.nodes.iter().position(|node| {
            (node.position.x - (2.0 * axis - original.x)).abs() < 1e-8
                && (node.position.y - original.y).abs() < 1e-8
        })
    };
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-8 * a.abs().max(b.abs()).max(1.0);
    let ei_at = |index: usize| effective_ei(model, input, index).ok();
    let ea_at = |index: usize| effective_ea(model, input, index).ok();
    let structure = model.nodes.iter().enumerate().all(|(index, _)| {
        let Some(mirror) = mirrored_node(index) else {
            return false;
        };
        let support = &input.nodes[index];
        let reflected = &input.nodes[mirror];
        let normal_matches = if matches!(support.support, SupportKind::Roller | SupportKind::Guided)
        {
            let a = support.normal_deg.to_radians();
            let b = reflected.normal_deg.to_radians();
            close((-a.cos()) * b.sin() - a.sin() * b.cos(), 0.0)
        } else {
            true
        };
        support.support == reflected.support && normal_matches
    }) && model.rods.iter().enumerate().all(|(index, rod)| {
        let (Some(a), Some(b)) = (mirrored_node(rod.start_node), mirrored_node(rod.end_node))
        else {
            return false;
        };
        model.rods.iter().enumerate().any(|(other, candidate)| {
            let same = candidate.start_node == a && candidate.end_node == b;
            let flipped = candidate.start_node == b && candidate.end_node == a;
            (same || flipped)
                && ei_at(index)
                    .zip(ei_at(other))
                    .is_some_and(|((a, a_numeric), (b, b_numeric))| {
                        a_numeric == b_numeric && close(a, b)
                    })
                && (!include_axial
                    || ea_at(index).zip(ea_at(other)).is_some_and(
                        |((a, a_numeric), (b, b_numeric))| a_numeric == b_numeric && close(a, b),
                    ))
                && rod.release_start_moment
                    == if same {
                        candidate.release_start_moment
                    } else {
                        candidate.release_end_moment
                    }
                && rod.release_end_moment
                    == if same {
                        candidate.release_end_moment
                    } else {
                        candidate.release_start_moment
                    }
        })
    });
    let loading = structure
        && model.nodes.iter().enumerate().all(|(index, _)| {
            let Some(mirror) = mirrored_node(index) else {
                return false;
            };
            let a = &input.nodes[index];
            let b = &input.nodes[mirror];
            close(a.fx, -b.fx) && close(a.fy, b.fy) && close(a.mz, -b.mz)
        })
        && model.rods.iter().enumerate().all(|(index, rod)| {
            let (Some(a), Some(b)) = (mirrored_node(rod.start_node), mirrored_node(rod.end_node))
            else {
                return false;
            };
            model.rods.iter().enumerate().any(|(other, candidate)| {
                let same = candidate.start_node == a && candidate.end_node == b;
                let flipped = candidate.start_node == b && candidate.end_node == a;
                if !same && !flipped {
                    return false;
                }
                let loads = &input.members[index];
                let mirrored = &input.members[other];
                if !close(loads.qx, -mirrored.qx)
                    || !close(loads.qy, mirrored.qy)
                    || loads.point_loads.len() != mirrored.point_loads.len()
                {
                    return false;
                }
                let mut unmatched = mirrored.point_loads.clone();
                for load in &loads.point_loads {
                    let Some(position) = unmatched.iter().position(|other_load| {
                        close(
                            load.xi,
                            if same {
                                other_load.xi
                            } else {
                                1.0 - other_load.xi
                            },
                        ) && close(load.fx, -other_load.fx)
                            && close(load.fy, other_load.fy)
                            && close(load.mz, -other_load.mz)
                    }) else {
                        return false;
                    };
                    unmatched.swap_remove(position);
                }
                true
            })
        });
    SymmetryCheck {
        symmetric: structure && loading,
        description: if !structure {
            "Геометрия, опоры, шарниры или жёсткости не обладают зеркальной симметрией".into()
        } else if loading {
            format!(
                "Геометрия, опоры, жёсткости и нагрузки зеркально симметричны относительно X={axis:.3}"
            )
        } else {
            format!("Геометрия и закрепления симметричны относительно X={axis:.3}, но нагрузки несимметричны")
        },
    }
}

fn check_symmetry_selected(
    model: &StructuralModel,
    input: &FemProject,
    request: &ForceMethodRequest,
    expansion: ThermalExpansion,
) -> SymmetryCheck {
    let mut selected_input = input.clone();
    if !request.include_force {
        for node in &mut selected_input.nodes {
            node.fx = 0.0;
            node.fy = 0.0;
            node.mz = 0.0;
        }
        for member in &mut selected_input.members {
            member.qx = 0.0;
            member.qy = 0.0;
            member.point_loads.clear();
        }
    }
    let base = check_symmetry(model, &selected_input, request.include_axial);
    let min_x = model
        .nodes
        .iter()
        .map(|node| node.position.x)
        .fold(f64::INFINITY, f64::min);
    let max_x = model
        .nodes
        .iter()
        .map(|node| node.position.x)
        .fold(f64::NEG_INFINITY, f64::max);
    let axis = (min_x + max_x) / 2.0;
    let mirror_node = |index: usize| {
        let point = model.nodes[index].position;
        model.nodes.iter().position(|node| {
            (node.position.x - (2.0 * axis - point.x)).abs() < 1e-8
                && (node.position.y - point.y).abs() < 1e-8
        })
    };
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-8 * a.abs().max(b.abs()).max(1.0);
    let thermal = !request.include_thermal
        || model.rods.iter().all(|rod| {
            let (Some(a), Some(b)) = (mirror_node(rod.start_node), mirror_node(rod.end_node))
            else {
                return false;
            };
            model.rods.iter().any(|candidate| {
                if !((candidate.start_node == a && candidate.end_node == b)
                    || (candidate.start_node == b && candidate.end_node == a))
                {
                    return false;
                }
                let first = rod.temperature.unwrap_or_default();
                let second = candidate.temperature.unwrap_or_default();
                let vertical = (model.nodes[rod.start_node].position.x
                    - model.nodes[rod.end_node].position.x)
                    .abs()
                    < 1e-9;
                let temperatures_match = if vertical {
                    close(first.upper_or_left, second.lower_or_right)
                        && close(first.lower_or_right, second.upper_or_left)
                } else {
                    close(first.upper_or_left, second.upper_or_left)
                        && close(first.lower_or_right, second.lower_or_right)
                };
                let alphas_match = model
                    .thermal_value(rod, expansion)
                    .ok()
                    .zip(model.thermal_value(candidate, expansion).ok())
                    .is_some_and(|(first, second)| {
                        first.numeric == second.numeric
                            && if first.numeric {
                                first
                                    .numeric_value()
                                    .zip(second.numeric_value())
                                    .is_some_and(|(a, b)| close(a, b))
                            } else {
                                close(first.symbolic_factor, second.symbolic_factor)
                            }
                    });
                temperatures_match && alphas_match
            })
        });
    let motion_vector = |node: usize| {
        model
            .supports
            .iter()
            .filter(|support| support.node == node)
            .fold([0.0; 3], |mut value, support| {
                match support.direction {
                    SupportDirection::Horizontal => value[0] += support.displacement,
                    SupportDirection::Vertical => value[1] += support.displacement,
                    SupportDirection::Rotation => value[2] += support.displacement,
                    SupportDirection::Normal => {
                        value[0] += support.displacement * support.normal_deg.to_radians().cos();
                        value[1] += support.displacement * support.normal_deg.to_radians().sin();
                    }
                }
                value
            })
    };
    let kinematic = !request.include_kinematic
        || model.nodes.iter().enumerate().all(|(index, _)| {
            let Some(mirror) = mirror_node(index) else {
                return false;
            };
            let a = motion_vector(index);
            let b = motion_vector(mirror);
            close(a[0], -b[0]) && close(a[1], b[1]) && close(a[2], -b[2])
        });
    SymmetryCheck {
        symmetric: base.symmetric && thermal && kinematic,
        description: format!(
            "{}; температура: {}; смещения опор: {}",
            base.description,
            if thermal {
                "симметрично"
            } else {
                "несимметрично"
            },
            if kinematic {
                "симметрично"
            } else {
                "несимметрично"
            }
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        fem::{MemberResult, PointLoad},
        Point, PropertyPreset, PropertyValue, Rod, StiffnessPreset, SupportDirection,
        SupportMotion, TemperatureLoad,
    };

    fn beam() -> (StructuralModel, FemProject) {
        let model = StructuralModel {
            nodes: [0.0, 2.0, 4.0]
                .into_iter()
                .zip(["A", "B", "C"])
                .map(|(x, id)| Node {
                    id: id.into(),
                    position: Point { x, y: 0.0 },
                })
                .collect(),
            rods: vec![Rod::blank("AB".into(), 0, 1), Rod::blank("BC".into(), 1, 2)],
            target_node: 2,
            ..Default::default()
        };
        let mut fem = FemProject::default();
        fem.reconcile(&model);
        fem.nodes[0].support = SupportKind::Fixed;
        fem.nodes[2].support = SupportKind::Roller;
        fem.nodes[2].normal_deg = 90.0;
        fem.nodes[1].fy = -10.0;
        (model, fem)
    }

    #[test]
    fn full_section_cut_matches_fem_with_axial_bending_and_member_loads() {
        let model = StructuralModel {
            nodes: [0.0, 4.0]
                .into_iter()
                .zip(["A", "B"])
                .map(|(x, id)| Node {
                    id: id.into(),
                    position: Point { x, y: 0.0 },
                })
                .collect(),
            rods: vec![Rod::blank("AB".into(), 0, 1)],
            target_node: 1,
            ..Default::default()
        };
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].support = SupportKind::Fixed;
        input.members[0].ea = 800.0;
        input.members[0].ei = 120.0;
        input.members[0].qy = -2.0;
        input.members[0].point_loads.push(PointLoad {
            xi: 0.25,
            fx: 5.0,
            fy: -3.0,
            mz: 1.0,
        });
        let direct = input.solve(&model).unwrap().actual;
        let request = ForceMethodRequest {
            section_cuts: vec![SectionCut {
                rod_id: "AB".into(),
                position: 0.5,
            }],
            include_axial: true,
            ..Default::default()
        };
        let result = calculate(&model, &input, &request).unwrap();
        assert_eq!(result.original_redundancy, 3);
        assert_eq!(result.actions.len(), 3);
        assert_eq!(result.section_cuts.len(), 1);
        assert_eq!(result.primary_model.rods.len(), 2);
        assert_eq!(result.primary_input.members[0].point_loads.len(), 1);
        assert!(result.primary_input.members[1].point_loads.is_empty());
        assert_eq!(result.primary_input.members[0].point_loads[0].xi, 0.5);
        assert!(result.max_compatibility_residual() < 1e-8);
        let cut = &result.section_cuts[0];
        for component in 0..3 {
            assert!(
                (result.final_case.displacements[cut.left_node][component]
                    - result.final_case.displacements[cut.right_node][component])
                    .abs()
                    < 1e-8
            );
        }
        for x in [0.5, 1.5, 2.5, 3.5] {
            let actual = if x < 2.0 {
                result.final_case.members[cut.left_rod].at(x)
            } else {
                result.final_case.members[cut.right_rod].at(x - 2.0)
            };
            let expected = direct.members[0].at(x);
            assert!((actual.n - expected.n).abs() < 1e-7, "N at {x}");
            assert!((actual.q - expected.q).abs() < 1e-7, "Q at {x}");
            assert!((actual.m - expected.m).abs() < 1e-7, "M at {x}");
        }
        for node in 0..2 {
            for component in 0..3 {
                assert!(
                    (result.final_case.reactions[node][component]
                        - direct.reactions[node][component])
                        .abs()
                        < 1e-7
                );
            }
        }
    }

    #[test]
    fn full_section_cut_rejects_invalid_position_and_existing_point_load() {
        let (model, mut input) = beam();
        input.members[0].point_loads.push(PointLoad {
            xi: 0.5,
            fy: -1.0,
            ..Default::default()
        });
        let request = |position| ForceMethodRequest {
            section_cuts: vec![SectionCut {
                rod_id: "AB".into(),
                position,
            }],
            ..Default::default()
        };
        assert!(calculate(&model, &input, &request(0.0))
            .unwrap_err()
            .contains("между 0 и 1"));
        assert!(calculate(&model, &input, &request(0.5))
            .unwrap_err()
            .contains("совпадает с сосредоточенной нагрузкой"));
    }

    #[test]
    fn full_section_cut_accepts_temperature_on_member() {
        let mut model = StructuralModel {
            nodes: [0.0, 4.0]
                .into_iter()
                .zip(["A", "B"])
                .map(|(x, id)| Node {
                    id: id.into(),
                    position: Point { x, y: 0.0 },
                })
                .collect(),
            rods: vec![Rod::blank("AB".into(), 0, 1)],
            target_node: 1,
            ..Default::default()
        };
        model.rods[0].temperature = Some(TemperatureLoad {
            upper_or_left: 10.0,
            lower_or_right: 0.0,
        });
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].support = SupportKind::Fixed;
        input.members[0].ea = 800.0;
        input.members[0].ei = 120.0;
        let result = calculate_with_expansion(
            &model,
            &input,
            &ForceMethodRequest {
                section_cuts: vec![SectionCut {
                    rod_id: "AB".into(),
                    position: 0.5,
                }],
                include_force: false,
                include_thermal: true,
                include_axial: true,
                ..Default::default()
            },
            ThermalExpansion::Numeric(1.0e-5),
        )
        .unwrap();
        assert_eq!(result.section_cuts.len(), 1);
        assert_eq!(result.thermal_terms[0].len(), 2);
        assert!(result
            .raw_thermal_terms
            .iter()
            .any(|value| value.abs() > 0.0));
    }

    #[test]
    fn new_eai_catalog_supports_axial_force_method_with_common_symbolic_e() {
        let (mut model, fem) = beam();
        model.stiffness_presets.push(StiffnessPreset {
            id: 1,
            name: "EAI".into(),
            e: PropertyValue::from_number(12_000.0),
            area: 1600.0,
            inertia: 213333.33,
            all_analytical: false,
        });
        for rod in &mut model.rods {
            rod.stiffness_preset_id = Some(1);
        }
        let request = ForceMethodRequest {
            support_releases: vec![SupportRelease {
                node_id: "C".into(),
                primary_support: SupportKind::Free,
                primary_normal_deg: 90.0,
            }],
            include_axial: true,
            ..Default::default()
        };
        let numeric = calculate(&model, &fem, &request).unwrap();
        model.stiffness_presets[0].e = PropertyValue::default();
        let symbolic = calculate(&model, &fem, &request).unwrap();
        assert!((numeric.redundants[0] - symbolic.redundants[0]).abs() < 1e-8);
        assert!(symbolic.max_compatibility_residual() < 1e-7);
    }

    #[test]
    fn full_analytical_eai_keeps_bending_method_and_rejects_unknown_axial_ratio() {
        let (mut model, fem) = beam();
        model.stiffness_presets.push(StiffnessPreset {
            id: 1,
            name: "EAI".into(),
            e: PropertyValue::from_number(12_000.0),
            area: 1600.0,
            inertia: 213333.33,
            all_analytical: false,
        });
        for rod in &mut model.rods {
            rod.stiffness_preset_id = Some(1);
        }
        let mut request = ForceMethodRequest {
            support_releases: vec![SupportRelease {
                node_id: "C".into(),
                primary_support: SupportKind::Free,
                primary_normal_deg: 90.0,
            }],
            ..Default::default()
        };
        let numeric = calculate(&model, &fem, &request).unwrap();
        model.stiffness_presets[0].e = PropertyValue::default();
        model.stiffness_presets[0].area = 2.0;
        model.stiffness_presets[0].inertia = 3.0;
        model.stiffness_presets[0].all_analytical = true;
        let analytical = calculate(&model, &fem, &request).unwrap();
        assert!((numeric.redundants[0] - analytical.redundants[0]).abs() < 1e-8);
        request.include_axial = true;
        assert!(calculate(&model, &fem, &request)
            .unwrap_err()
            .contains("отношения A₀/I₀"));
    }

    #[test]
    fn analytical_eai_reproduces_pre1_canonical_system_with_member_cut() {
        let positions = [
            (0.0, 0.0),
            (6.0, 0.0),
            (12.0, 0.0),
            (0.0, 3.0),
            (0.0, 9.0),
            (6.0, 9.0),
            (6.0, 3.0),
        ];
        let mut model = StructuralModel {
            nodes: positions
                .into_iter()
                .zip(["A", "B", "C", "D", "E", "F", "G"])
                .map(|((x, y), id)| Node {
                    id: id.into(),
                    position: Point { x, y },
                })
                .collect(),
            rods: [
                ("AD", 0, 3),
                ("DE", 3, 4),
                ("EF", 4, 5),
                ("FG", 5, 6),
                ("GB", 6, 1),
                ("BC", 1, 2),
                ("DG", 3, 6),
            ]
            .into_iter()
            .map(|(id, start, end)| Rod::blank(id.into(), start, end))
            .collect(),
            target_node: 0,
            ..Default::default()
        };
        model.rods[6].release_start_moment = true;
        model.rods[6].release_end_moment = true;
        model.rigidity_presets = [2.0, 3.0]
            .into_iter()
            .enumerate()
            .map(|(index, factor)| PropertyPreset {
                id: index as u32 + 2,
                name: format!("{factor} EI"),
                value: PropertyValue {
                    symbolic_factor: factor,
                    ..Default::default()
                },
            })
            .collect();
        model.stiffness_presets = [3.0, 2.0]
            .into_iter()
            .enumerate()
            .map(|(index, inertia)| StiffnessPreset {
                id: index as u32 + 1,
                name: format!("{inertia} E₀I₀"),
                e: PropertyValue::default(),
                area: 1.0,
                inertia,
                all_analytical: true,
            })
            .collect();
        for (index, rod) in model.rods.iter_mut().enumerate() {
            let horizontal = [2, 5, 6].contains(&index);
            rod.stiffness_preset_id = Some(if horizontal { 2 } else { 1 });
            if index != 6 {
                rod.rigidity_preset_id = Some(if horizontal { 2 } else { 3 });
            }
        }
        let mut fem = FemProject::default();
        fem.reconcile(&model);
        fem.nodes[0].support = SupportKind::Pin;
        fem.nodes[1].support = SupportKind::Roller;
        fem.nodes[2].support = SupportKind::Roller;
        fem.nodes[3].fx = 9.0;
        fem.nodes[5].mz = 12.0;
        fem.members[5].qy = -2.0;
        let request = ForceMethodRequest {
            support_releases: vec![SupportRelease {
                node_id: "C".into(),
                primary_support: SupportKind::Free,
                primary_normal_deg: 90.0,
            }],
            member_cuts: vec!["DG".into()],
            educational_rounding: true,
            ..Default::default()
        };
        let analytical = calculate(&model, &fem, &request).unwrap();
        assert_eq!(analytical.actions[0].cut_rod, Some(6));
        assert_eq!(analytical.flexibility_scale, 1.0);
        assert_eq!(analytical.equations[0].coefficients, vec![156.0, -90.0]);
        assert_eq!(analytical.equations[1].coefficients, vec![-90.0, 180.0]);
        assert_eq!(
            analytical
                .equations
                .iter()
                .map(|eq| eq.free_term)
                .collect::<Vec<_>>(),
            vec![27.0, -873.0]
        );
        assert_eq!(analytical.redundants, vec![3.7, 6.71]);
        for rod in &mut model.rods {
            rod.stiffness_preset_id = None;
        }
        let legacy = calculate(&model, &fem, &request).unwrap();
        assert_eq!(
            legacy
                .equations
                .iter()
                .map(|eq| eq.coefficients.clone())
                .collect::<Vec<_>>(),
            analytical
                .equations
                .iter()
                .map(|eq| eq.coefficients.clone())
                .collect::<Vec<_>>()
        );
        assert_eq!(legacy.redundants, analytical.redundants);
    }

    fn cut_member_fixture() -> (StructuralModel, FemProject) {
        let positions = [
            (0.0, 0.0),
            (0.0, 1.5),
            (0.0, 3.0),
            (4.0, 3.0),
            (4.0, 1.5),
            (4.0, 0.0),
        ];
        let mut model = StructuralModel {
            nodes: positions
                .into_iter()
                .zip(["A", "D", "B", "C", "E", "F"])
                .map(|((x, y), id)| Node {
                    id: id.into(),
                    position: Point { x, y },
                })
                .collect(),
            rods: [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5), (1, 4)]
                .into_iter()
                .enumerate()
                .map(|(index, (a, b))| Rod::blank(format!("R{index}"), a, b))
                .collect(),
            target_node: 2,
            ..Default::default()
        };
        model.rods[5].release_start_moment = true;
        model.rods[5].release_end_moment = true;
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.nodes[0].support = SupportKind::Pin;
        input.nodes[5].support = SupportKind::Roller;
        for member in &mut input.members[..5] {
            member.ea = 1000.0;
            member.ei = 100.0;
        }
        // Разрезанный стержень не участвует в интегралах метода сил.
        input.members[5].ea = 0.0;
        input.members[5].ei = 0.0;
        (model, input)
    }

    #[test]
    fn cut_double_hinged_member_accepts_both_axial_signs_without_ea() {
        let (model, mut input) = cut_member_fixture();
        let request = ForceMethodRequest {
            member_cuts: vec!["R5".into()],
            include_axial: true,
            ..Default::default()
        };
        for sign in [-1.0, 1.0] {
            input.nodes[1].fx = -10.0 * sign;
            input.nodes[4].fx = 10.0 * sign;
            let result = calculate(&model, &input, &request).unwrap();
            assert_eq!(result.cut_members, vec![5]);
            assert_eq!(result.actions[0].cut_rod, Some(5));
            let pair = &result.actions[0].applied;
            assert_eq!(pair.len(), 2);
            assert!((pair[0].fx + pair[1].fx).abs() < 1e-12);
            assert!((pair[0].fy + pair[1].fy).abs() < 1e-12);
            assert!(result.redundants[0] * sign > 0.0);
            assert!((result.final_case.members[5].at(2.0).n - result.redundants[0]).abs() < 1e-10);
            assert!(result.primary_actual.members[5].at(2.0).n.abs() < 1e-12);
            assert!(result.terms[0][0].iter().all(|term| term.rod_id != "R5"));
            assert!(result.max_compatibility_residual() < 1e-8);
            assert!(result.checks.force_balance_x.abs() < 1e-8);
            assert!(result.checks.force_balance_y.abs() < 1e-8);
            assert!(result.checks.moment_balance.abs() < 1e-8);
        }
    }

    #[test]
    fn heated_double_hinged_member_can_be_replaced_without_ea() {
        let (mut model, mut input) = cut_member_fixture();
        model.rods[5].temperature = Some(TemperatureLoad {
            upper_or_left: 20.0,
            lower_or_right: 0.0,
        });
        let request = ForceMethodRequest {
            member_cuts: vec!["R5".into()],
            include_force: false,
            include_thermal: true,
            ..Default::default()
        };
        let original = calculate(&model, &input, &request).unwrap();
        assert_eq!(original.thermal_terms[0].len(), 1);
        assert!(original.thermal_terms[0][0].removed_member);
        assert_eq!(original.thermal_terms[0][0].normal_area, 4.0);
        assert_eq!(original.raw_symbolic_thermal_terms[0], 40.0);
        assert!(original.symbolic_redundants[0] < 0.0);
        assert!(original.max_compatibility_residual() < 1e-8);

        model.rods[5].start_node = 4;
        model.rods[5].end_node = 1;
        input.reconcile(&model);
        let reversed = calculate(&model, &input, &request).unwrap();
        assert!((reversed.symbolic_redundants[0] - original.symbolic_redundants[0]).abs() < 1e-9);

        let numeric =
            calculate_with_expansion(&model, &input, &request, ThermalExpansion::Numeric(1.0e-5))
                .unwrap();
        assert!((numeric.raw_thermal_terms[0] - 4.0e-4).abs() < 1e-12);
    }

    #[test]
    fn reversing_cut_member_endpoints_keeps_physical_pair_and_n() {
        let (mut model, mut input) = cut_member_fixture();
        input.nodes[1].fx = -10.0;
        input.nodes[4].fx = 10.0;
        let request = ForceMethodRequest {
            member_cuts: vec!["R5".into()],
            include_axial: true,
            ..Default::default()
        };
        let original = calculate(&model, &input, &request).unwrap();
        model.rods[5].start_node = 4;
        model.rods[5].end_node = 1;
        input.reconcile(&model);
        let reversed = calculate(&model, &input, &request).unwrap();
        assert!((original.redundants[0] - reversed.redundants[0]).abs() < 1e-9);
        assert!(
            (original.final_case.members[5].at(2.0).n - reversed.final_case.members[5].at(2.0).n)
                .abs()
                < 1e-9
        );
        let first = &original.actions[0].applied;
        let second = &reversed.actions[0].applied;
        assert_eq!(first[0].node, second[1].node);
        assert!((first[0].fx - second[1].fx).abs() < 1e-12);
    }

    #[test]
    fn cut_rejects_loaded_unhinged_and_duplicate_members() {
        let (mut model, mut input) = cut_member_fixture();
        let request = |ids: Vec<String>| ForceMethodRequest {
            member_cuts: ids,
            ..Default::default()
        };
        model.rods[5].release_end_moment = false;
        assert!(calculate(&model, &input, &request(vec!["R5".into()]))
            .unwrap_err()
            .contains("шарниры"));
        model.rods[5].release_end_moment = true;
        input.members[5].qy = -1.0;
        assert!(calculate(&model, &input, &request(vec!["R5".into()]))
            .unwrap_err()
            .contains("нагрузки"));
        input.members[5].qy = 0.0;
        assert!(
            calculate(&model, &input, &request(vec!["R5".into(), "R5".into()]))
                .unwrap_err()
                .contains("повторно")
        );
    }

    fn matches_direct_fem(
        result: &ForceMethodResult,
        reference: &LoadCaseResult,
        original_nodes: usize,
    ) {
        for (calculated, expected) in result.final_case.members.iter().zip(&reference.members) {
            for x in [0.2, 0.5, 0.8] {
                let x = x * calculated.length;
                let actual = calculated.at(x);
                let expected = expected.at(x);
                for (a, b) in [
                    (actual.m, expected.m),
                    (actual.q, expected.q),
                    (actual.n, expected.n),
                ] {
                    assert!((a - b).abs() <= 1e-7 * b.abs().max(1.0), "force {a} != {b}");
                }
            }
        }
        for (actual, expected) in result
            .final_case
            .reactions
            .iter()
            .take(original_nodes)
            .zip(&reference.reactions)
        {
            for (a, b) in actual.iter().zip(expected) {
                assert!(
                    (a - b).abs() <= 1e-7 * b.abs().max(1.0),
                    "reaction {a} != {b}"
                );
            }
        }
        assert!(result.final_case.reactions[original_nodes..]
            .iter()
            .flatten()
            .all(|value| value.abs() < 1e-9));
    }

    #[test]
    fn one_redundant_support_reproduces_numeric_fem() {
        let (model, mut fem) = beam();
        for member in &mut fem.members {
            member.ea = 1.0e6;
            member.ei = 100.0;
        }
        let reference = fem.solve(&model).unwrap();
        let request = ForceMethodRequest {
            support_releases: vec![SupportRelease {
                node_id: "C".into(),
                primary_support: SupportKind::Free,
                primary_normal_deg: 90.0,
            }],
            include_axial: true,
            ..Default::default()
        };
        let result = calculate(&model, &fem, &request).unwrap();
        assert_eq!(result.original_redundancy, 1);
        assert!(
            (result.final_case.reactions[2][1] - reference.actual.reactions[2][1]).abs() < 1e-6,
            "method={} fem={} x={} delta={:?} free={:?}",
            result.final_case.reactions[2][1],
            reference.actual.reactions[2][1],
            result.redundants[0],
            result.raw_matrix,
            result.raw_free_terms
        );
        assert!(result.max_compatibility_residual() < 1e-8);
    }

    #[test]
    fn assigned_ei_overrides_fem_ei_in_flexibilities_and_survives_transfer() {
        let (mut model, mut fem) = beam();
        for member in &mut fem.members {
            member.ea = 1000.0;
            member.ei = 100.0;
        }
        let request = ForceMethodRequest {
            support_releases: vec![SupportRelease {
                node_id: "C".into(),
                primary_support: SupportKind::Free,
                primary_normal_deg: 90.0,
            }],
            ..Default::default()
        };
        let equal = calculate(&model, &fem, &request).unwrap();
        assert!((equal.final_case.reactions[2][1] - 3.125).abs() < 1e-8);

        model.rigidity_presets = vec![
            PropertyPreset {
                id: 1,
                name: "EI".into(),
                value: PropertyValue::default(),
            },
            PropertyPreset {
                id: 2,
                name: "2EI".into(),
                value: PropertyValue {
                    symbolic_factor: 2.0,
                    ..PropertyValue::default()
                },
            },
        ];
        model.rods[0].rigidity_preset_id = Some(1);
        model.rods[1].rigidity_preset_id = Some(2);
        let mut analytic_input = fem.clone();
        for member in &mut analytic_input.members {
            member.ei = 0.0;
        }
        let analytic = calculate(
            &model,
            &analytic_input,
            &ForceMethodRequest {
                educational_rounding: true,
                ..request.clone()
            },
        )
        .unwrap();
        assert_eq!(analytic.flexibility_scale, 1.0);
        assert_eq!(
            analytic.equations[0].coefficients[0],
            round2(analytic.raw_matrix[0][0])
        );
        let symbolic = calculate(&model, &fem, &request).unwrap();
        assert!((symbolic.final_case.reactions[2][1] - 10.0 / 3.0).abs() < 1e-8);
        let symbolic_fem = fem.solve(&model).unwrap();
        assert!((symbolic_fem.actual.reactions[2][1] - 10.0 / 3.0).abs() < 1e-8);
        let transferred = symbolic_fem.apply_to_model(&model, &fem).unwrap();
        assert_eq!(transferred.rods[0].rigidity_preset_id, Some(1));
        assert_eq!(transferred.rods[1].rigidity_preset_id, Some(2));

        model.rigidity_presets[0].value = PropertyValue::from_number(100.0);
        model.rigidity_presets[1].value = PropertyValue::from_number(200.0);
        let numeric = calculate(&model, &fem, &request).unwrap();
        assert!((numeric.final_case.reactions[2][1] - 10.0 / 3.0).abs() < 1e-8);
        let numeric_fem = fem.solve(&model).unwrap();
        assert!((numeric_fem.actual.reactions[2][1] - 10.0 / 3.0).abs() < 1e-8);

        for member in &mut fem.members {
            member.ei = 0.0;
        }
        assert!((fem.solve(&model).unwrap().actual.reactions[2][1] - 10.0 / 3.0).abs() < 1e-8);
        model.rigidity_presets[0].value = PropertyValue::default();
        model.rigidity_presets[1].value = PropertyValue {
            symbolic_factor: 2.0,
            ..PropertyValue::default()
        };
        assert!(fem.solve(&model).unwrap_err().contains("численные EA/EI"));
    }

    #[test]
    fn fixed_to_pin_releases_a_moment() {
        let directions =
            released_directions(SupportKind::Fixed, 90.0, SupportKind::Pin, 90.0).unwrap();
        assert_eq!(directions.len(), 1);
        assert_eq!(directions[0].1, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn concentrated_member_load_keeps_exact_flexibility_integral() {
        let (model, mut fem) = beam();
        for member in &mut fem.members {
            member.ea = 1000.0;
            member.ei = 100.0;
        }
        fem.members[0].point_loads.push(PointLoad {
            xi: 0.3,
            fx: 0.0,
            fy: -2.0,
            mz: 0.0,
        });
        let reference = fem.solve(&model).unwrap();
        let result = calculate(
            &model,
            &fem,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "C".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                include_axial: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            (result.final_case.reactions[2][1] - reference.actual.reactions[2][1]).abs() < 1e-7
        );
        for (calculated, expected) in result
            .final_case
            .members
            .iter()
            .zip(&reference.actual.members)
        {
            for x in [0.1, 0.5, 0.8] {
                let x = x * calculated.length;
                assert!((calculated.at(x).m - expected.at(x).m).abs() < 1e-7);
                assert!((calculated.at(x).q - expected.at(x).q).abs() < 1e-7);
            }
        }
    }

    #[test]
    fn educational_rounding_changes_recorded_steps_only_when_enabled() {
        let (model, mut fem) = beam();
        for member in &mut fem.members {
            member.ea = 1000.0;
            member.ei = 100.0;
        }
        let release = SupportRelease {
            node_id: "C".into(),
            primary_support: SupportKind::Free,
            primary_normal_deg: 90.0,
        };
        let exact = calculate(
            &model,
            &fem,
            &ForceMethodRequest {
                support_releases: vec![release.clone()],
                ..Default::default()
            },
        )
        .unwrap();
        let rounded = calculate(
            &model,
            &fem,
            &ForceMethodRequest {
                support_releases: vec![release],
                educational_rounding: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!((exact.redundants[0] - 3.125).abs() < 1e-10);
        // The two member contributions are rounded separately before summing.
        assert_eq!(rounded.flexibility_scale, 100.0);
        assert!(
            (rounded.equations[0].coefficients[0] - 21.34).abs() < 1e-10,
            "{:?} {:?} {:?}",
            rounded.equations[0].coefficients,
            rounded.equations[0].free_term,
            rounded.redundants
        );
        assert!((rounded.equations[0].free_term + 66.67).abs() < 1e-10);
        assert!((rounded.redundants[0] - 3.12).abs() < 1e-10);
    }

    #[test]
    fn educational_rounding_scales_large_ei_before_rounding() {
        let (model, mut fem) = beam();
        for member in &mut fem.members {
            member.ea = 1.0e9;
            member.ei = 1.0e6;
        }
        let result = calculate(
            &model,
            &fem,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "C".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                educational_rounding: true,
                include_axial: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result.flexibility_scale, 1.0e6);
        assert!(result.equations[0].coefficients[0] > 1.0);
        assert!(result.redundants[0] > 3.0 && result.redundants[0] < 3.3);
    }

    #[test]
    fn educational_rounding_uses_each_piece_before_member_sum() {
        let first = MemberResult {
            length: 2.0,
            end_forces: [0.0, 0.0, -0.0049, 0.0, 0.0, 0.0],
            qx_local: 0.0,
            qy_local: 0.0,
            point_loads_local: vec![PointLoad {
                xi: 0.5,
                fx: 0.0,
                fy: 0.0,
                mz: 0.0,
            }],
        };
        let mut second = first.clone();
        second.end_forces[2] = -1.0;
        second.point_loads_local.clear();
        let first = PiecewiseMemberForces::from_member(&first).unwrap();
        let second = PiecewiseMemberForces::from_member(&second).unwrap();
        let products = first
            .integrate_product_parts(&second, ForceQuantity::Moment, ForceQuantity::Moment)
            .unwrap();
        assert_eq!(products.len(), 2);
        assert!((products[0].value - 0.0049).abs() < 1e-12);
        assert!((products[1].value - 0.0049).abs() < 1e-12);
        let raw_total = products.iter().map(|part| part.value).sum::<f64>();
        let mut term = FlexibilityTerm {
            rod_id: "AB".into(),
            parts: products
                .iter()
                .map(|part| FlexibilityPart {
                    start: part.start,
                    end: part.end,
                    bending: part.value,
                    axial: 0.0,
                    total: part.value,
                })
                .collect(),
            bending: raw_total,
            axial: 0.0,
            total: raw_total,
        };
        round_flexibility_term(&mut term, 1.0);
        assert_eq!(round2(raw_total), 0.01);
        assert_eq!(term.parts[0].total, 0.0);
        assert_eq!(term.parts[1].total, 0.0);
        assert_eq!(term.total, 0.0);
    }

    #[test]
    fn symbolic_ei_cannot_be_mixed_with_numeric_axial_flexibility() {
        let (model, mut fem) = beam();
        for member in &mut fem.members {
            member.ea = 1000.0;
            member.ei = 0.0;
        }
        let error = calculate(
            &model,
            &fem,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "C".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                include_axial: true,
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(error.contains("численных EI"));
    }

    #[test]
    fn numeric_ei_preset_is_accepted_when_fem_ei_field_is_empty() {
        let (mut model, mut fem) = beam();
        model.rigidity_presets.push(PropertyPreset {
            id: 5,
            name: "EI=100".into(),
            value: PropertyValue::from_number(100.0),
        });
        for rod in &mut model.rods {
            rod.rigidity_preset_id = Some(5);
        }
        for member in &mut fem.members {
            member.ea = 1000.0;
            member.ei = 0.0;
        }
        let result = calculate(
            &model,
            &fem,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "C".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                include_axial: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!((result.redundants[0] - 3.125).abs() < 1e-10);
    }

    #[test]
    fn symmetry_check_includes_hinge_ends_and_loads() {
        let (mut model, mut fem) = beam();
        fem.nodes[0].support = SupportKind::Pin;
        fem.nodes[2].support = SupportKind::Pin;
        assert!(check_symmetry(&model, &fem, false).symmetric);
        model.rods[0].release_end_moment = true;
        assert!(!check_symmetry(&model, &fem, false).symmetric);
        model.rods[0].release_end_moment = false;
        fem.nodes[1].fx = 1.0;
        let check = check_symmetry(&model, &fem, false);
        assert!(!check.symmetric);
        assert!(check.description.contains("нагрузки"));
    }

    #[test]
    fn optional_symmetry_uses_only_selected_effects() {
        let (mut model, mut fem) = beam();
        fem.nodes[0].support = SupportKind::Pin;
        fem.nodes[2].support = SupportKind::Pin;
        let request = ForceMethodRequest {
            include_force: false,
            include_thermal: true,
            ..Default::default()
        };
        assert!(
            check_symmetry_selected(&model, &fem, &request, ThermalExpansion::Symbolic).symmetric
        );
        model.rods[0].temperature = Some(TemperatureLoad {
            upper_or_left: 10.0,
            lower_or_right: 0.0,
        });
        assert!(
            !check_symmetry_selected(&model, &fem, &request, ThermalExpansion::Symbolic).symmetric
        );
        model.rods[1].temperature = model.rods[0].temperature;
        assert!(
            check_symmetry_selected(&model, &fem, &request, ThermalExpansion::Symbolic).symmetric
        );
        let request = ForceMethodRequest {
            include_force: false,
            include_kinematic: true,
            ..Default::default()
        };
        model.supports.push(SupportMotion {
            node: 0,
            direction: SupportDirection::Vertical,
            normal_deg: 90.0,
            displacement: 0.01,
            unit_x_reaction: 0.0,
            unit_y_reaction: 0.0,
            unit_rotation_reaction: 0.0,
        });
        assert!(
            !check_symmetry_selected(&model, &fem, &request, ThermalExpansion::Symbolic).symmetric
        );
    }

    #[test]
    fn symmetry_check_matches_each_concentrated_load_once() {
        let (model, mut fem) = beam();
        fem.nodes[0].support = SupportKind::Pin;
        fem.nodes[2].support = SupportKind::Pin;
        let downward = PointLoad {
            xi: 0.25,
            fx: 0.0,
            fy: -1.0,
            mz: 0.0,
        };
        fem.members[0].point_loads = vec![downward.clone(), downward];
        fem.members[1].point_loads = vec![
            PointLoad {
                xi: 0.75,
                fx: 0.0,
                fy: -1.0,
                mz: 0.0,
            },
            PointLoad {
                xi: 0.75,
                fx: 0.0,
                fy: -2.0,
                mz: 0.0,
            },
        ];
        assert!(!check_symmetry(&model, &fem, false).symmetric);
        fem.members[1].point_loads[1].fy = -1.0;
        assert!(check_symmetry(&model, &fem, false).symmetric);
    }

    #[test]
    fn unselected_effects_do_not_change_force_solution() {
        let (mut model, fem) = beam();
        let request = ForceMethodRequest {
            support_releases: vec![SupportRelease {
                node_id: "C".into(),
                primary_support: SupportKind::Free,
                primary_normal_deg: 90.0,
            }],
            ..Default::default()
        };
        let baseline = calculate(&model, &fem, &request).unwrap();
        model.rods[0].temperature = Some(TemperatureLoad {
            upper_or_left: 10.0,
            lower_or_right: 0.0,
        });
        model.supports.push(SupportMotion {
            node: 0,
            direction: SupportDirection::Vertical,
            normal_deg: 90.0,
            displacement: 0.01,
            unit_x_reaction: 0.0,
            unit_y_reaction: 0.0,
            unit_rotation_reaction: 0.0,
        });
        let unchanged = calculate(&model, &fem, &request).unwrap();
        assert!((unchanged.redundants[0] - baseline.redundants[0]).abs() < 1e-10);
        assert!(unchanged.thermal_terms[0].is_empty());
        assert!(unchanged.kinematic_terms[0].is_empty());
    }

    #[test]
    fn released_support_motion_enters_compatibility() {
        let (mut model, fem) = beam();
        model.supports.push(SupportMotion {
            node: 2,
            direction: SupportDirection::Vertical,
            normal_deg: 90.0,
            displacement: 0.01,
            unit_x_reaction: 0.0,
            unit_y_reaction: 0.0,
            unit_rotation_reaction: 0.0,
        });
        let result = calculate(
            &model,
            &fem,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "C".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                include_force: false,
                include_kinematic: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!((result.kinematic_terms[0][0].unit_reaction - 1.0).abs() < 1e-10);
        assert!((result.raw_kinematic_terms[0] + 0.01).abs() < 1e-10);
        assert!((result.stiffness_redundants[0] - 0.01 / result.raw_matrix[0][0]).abs() < 1e-10);
        let educational = calculate(
            &model,
            &fem,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "C".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                include_force: false,
                include_kinematic: true,
                educational_rounding: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(educational.kinematic_rhs_scale >= 10_000.0);
        assert!(
            (educational.stiffness_redundants[0] - result.stiffness_redundants[0]).abs() < 1e-6
        );
    }

    #[test]
    fn thermal_effect_uses_unit_diagram_and_symbolic_alpha() {
        let (mut model, fem) = beam();
        model.rods[0].temperature = Some(TemperatureLoad {
            upper_or_left: 10.0,
            lower_or_right: 0.0,
        });
        let result = calculate(
            &model,
            &fem,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "C".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                include_force: false,
                include_thermal: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result.thermal_terms[0].len(), 1);
        assert!(result.thermal_terms[0][0].symbolic_alpha);
        assert!(result.thermal_terms[0][0].moment_area.abs() > 0.0);
        assert!(
            (result.raw_matrix[0][0] * result.symbolic_redundants[0]
                + result.raw_symbolic_thermal_terms[0])
                .abs()
                < 1e-9
        );
        assert!(result.symbolic_case.is_some());
        assert!(result
            .checks
            .symbolic_balance
            .unwrap()
            .iter()
            .all(|value| value.abs() < 1e-8));
        assert!(crate::docx_report::build_force_method_word_report(&model, &fem, &result).is_ok());
        let numeric = calculate_with_expansion(
            &model,
            &fem,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "C".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                include_force: false,
                include_thermal: true,
                ..Default::default()
            },
            ThermalExpansion::Numeric(1.0e-5),
        )
        .unwrap();
        assert!(numeric.symbolic_case.is_none());
        assert!(numeric
            .checks
            .stiffness_balance
            .unwrap()
            .iter()
            .all(|value| value.abs() < 1e-8));
        assert!(
            (numeric.stiffness_redundants[0] - result.symbolic_redundants[0] * 1.0e-5).abs()
                < 1e-10
        );
        let tiny = calculate_with_expansion(
            &model,
            &fem,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "C".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                include_force: false,
                include_thermal: true,
                educational_rounding: true,
                ..Default::default()
            },
            ThermalExpansion::Numeric(1.0e-22),
        )
        .unwrap();
        assert!(tiny.raw_thermal_terms[0].abs() < 1e-14);
        assert_ne!(tiny.stiffness_redundants[0], 0.0);
        assert!(tiny.stiffness_case.is_some());
    }

    #[test]
    fn thermal_free_term_is_independent_of_member_endpoint_order() {
        let (mut model, mut fem) = beam();
        model.rods[0].temperature = Some(TemperatureLoad {
            upper_or_left: 10.0,
            lower_or_right: 0.0,
        });
        let request = ForceMethodRequest {
            support_releases: vec![SupportRelease {
                node_id: "C".into(),
                primary_support: SupportKind::Free,
                primary_normal_deg: 90.0,
            }],
            include_force: false,
            include_thermal: true,
            ..Default::default()
        };
        let original = calculate(&model, &fem, &request).unwrap();
        model.rods[0].start_node = 1;
        model.rods[0].end_node = 0;
        fem.reconcile(&model);
        let reversed = calculate(&model, &fem, &request).unwrap();
        assert!(
            (original.raw_symbolic_thermal_terms[0] - reversed.raw_symbolic_thermal_terms[0]).abs()
                < 1e-9,
            "original={}, reversed={}, areas={:?}/{:?}",
            original.raw_symbolic_thermal_terms[0],
            reversed.raw_symbolic_thermal_terms[0],
            original.thermal_terms[0][0].moment_area,
            reversed.thermal_terms[0][0].moment_area
        );
    }

    #[test]
    fn uniform_temperature_axial_term_is_endpoint_invariant() {
        let (mut model, mut fem) = beam();
        model.rods[0].temperature = Some(TemperatureLoad {
            upper_or_left: 10.0,
            lower_or_right: 10.0,
        });
        let request = ForceMethodRequest {
            support_releases: vec![SupportRelease {
                node_id: "C".into(),
                primary_support: SupportKind::Free,
                primary_normal_deg: 90.0,
            }],
            include_force: false,
            include_thermal: true,
            ..Default::default()
        };
        let original = calculate(&model, &fem, &request).unwrap();
        model.rods[0].start_node = 1;
        model.rods[0].end_node = 0;
        fem.reconcile(&model);
        let reversed = calculate(&model, &fem, &request).unwrap();
        assert!(
            (original.raw_symbolic_thermal_terms[0] - reversed.raw_symbolic_thermal_terms[0]).abs()
                < 1e-9
        );
    }

    #[test]
    fn combined_numeric_effects_produce_report_in_educational_mode() {
        let (mut model, mut fem) = beam();
        for member in &mut fem.members {
            member.ei = 10.0;
        }
        model.rods[0].temperature = Some(TemperatureLoad {
            upper_or_left: 10.0,
            lower_or_right: 0.0,
        });
        model.supports.push(SupportMotion {
            node: 2,
            direction: SupportDirection::Vertical,
            normal_deg: 90.0,
            displacement: 0.01,
            unit_x_reaction: 0.0,
            unit_y_reaction: 0.0,
            unit_rotation_reaction: 0.0,
        });
        let result = calculate_with_expansion(
            &model,
            &fem,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "C".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                include_thermal: true,
                include_kinematic: true,
                educational_rounding: true,
                ..Default::default()
            },
            ThermalExpansion::Numeric(1.0e-5),
        )
        .unwrap();
        assert!(result.raw_thermal_terms[0].abs() > 0.0);
        assert!(result.raw_kinematic_terms[0].abs() > 0.0);
        assert!(result.symbolic_case.is_none());
        assert!(crate::docx_report::build_force_method_word_report(&model, &fem, &result).is_ok());
    }

    #[test]
    fn cut_existing_hinge_into_two_cantilevers_reproduces_fem() {
        let mut model = StructuralModel {
            nodes: [0.0, 2.0, 4.0]
                .into_iter()
                .zip(["A", "B", "C"])
                .map(|(x, id)| Node {
                    id: id.into(),
                    position: Point { x, y: 0.0 },
                })
                .collect(),
            rods: vec![Rod::blank("AB".into(), 0, 1), Rod::blank("BC".into(), 1, 2)],
            target_node: 1,
            ..Default::default()
        };
        model.rods[1].release_start_moment = true;
        let mut fem = FemProject::default();
        fem.reconcile(&model);
        fem.nodes[0].support = SupportKind::Fixed;
        fem.nodes[2].support = SupportKind::Fixed;
        fem.nodes[1].fy = -10.0;
        for member in &mut fem.members {
            member.ea = 1000.0;
            member.ei = 100.0;
        }
        let reference = fem.solve(&model).unwrap();
        let request = ForceMethodRequest {
            hinge_cuts: vec![HingeCut {
                node_id: "B".into(),
                separated_rods: vec!["BC".into()],
            }],
            include_axial: true,
            ..Default::default()
        };
        let result = calculate(&model, &fem, &request).unwrap();
        assert_eq!(result.original_redundancy, 2);
        assert_eq!(result.actions.len(), 2);
        for (action, (fx, fy)) in result.actions.iter().zip([(1.0, 0.0), (0.0, 1.0)]) {
            assert_eq!(action.applied.len(), 2);
            assert_eq!((action.applied[0].fx, action.applied[0].fy), (fx, fy));
            assert_eq!((action.applied[1].fx, action.applied[1].fy), (-fx, -fy));
            assert!(action.applied.iter().all(|load| load.mz == 0.0));
        }
        matches_direct_fem(&result, &reference.actual, model.nodes.len());
    }

    #[test]
    fn cut_one_branch_of_three_rod_hinge_reproduces_fem() {
        let mut model = StructuralModel {
            nodes: [(0.0, 0.0), (2.0, 0.0), (4.0, 0.0), (2.0, 2.0)]
                .into_iter()
                .zip(["A", "B", "C", "D"])
                .map(|((x, y), id)| Node {
                    id: id.into(),
                    position: Point { x, y },
                })
                .collect(),
            rods: vec![
                Rod::blank("AB".into(), 0, 1),
                Rod::blank("BC".into(), 1, 2),
                Rod::blank("BD".into(), 1, 3),
            ],
            target_node: 1,
            ..Default::default()
        };
        model.rods[1].release_start_moment = true;
        model.rods[2].release_start_moment = true;
        let mut fem = FemProject::default();
        fem.reconcile(&model);
        fem.nodes[0].support = SupportKind::Pin;
        fem.nodes[2].support = SupportKind::Fixed;
        fem.nodes[3].support = SupportKind::Pin;
        fem.nodes[1].fy = -10.0;
        for member in &mut fem.members {
            member.ea = 1000.0;
            member.ei = 100.0;
        }
        let reference = fem.solve(&model).unwrap();
        for separated_rods in [vec!["BC".into()], vec!["AB".into(), "BD".into()]] {
            let result = calculate(
                &model,
                &fem,
                &ForceMethodRequest {
                    hinge_cuts: vec![HingeCut {
                        node_id: "B".into(),
                        separated_rods,
                    }],
                    include_axial: true,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(result.original_redundancy, 2);
            matches_direct_fem(&result, &reference.actual, model.nodes.len());
        }
    }

    #[test]
    fn two_cuts_at_four_rod_hinge_reproduce_fem() {
        let mut model = StructuralModel {
            nodes: [(0.0, 0.0), (2.0, 0.0), (4.0, 0.0), (2.0, 2.0), (2.0, -2.0)]
                .into_iter()
                .zip(["A", "B", "C", "D", "E"])
                .map(|((x, y), id)| Node {
                    id: id.into(),
                    position: Point { x, y },
                })
                .collect(),
            rods: vec![
                Rod::blank("AB".into(), 0, 1),
                Rod::blank("BC".into(), 1, 2),
                Rod::blank("BD".into(), 1, 3),
                Rod::blank("BE".into(), 1, 4),
            ],
            target_node: 1,
            ..Default::default()
        };
        for rod in &mut model.rods[1..] {
            rod.release_start_moment = true;
        }
        let mut fem = FemProject::default();
        fem.reconcile(&model);
        fem.nodes[0].support = SupportKind::Pin;
        fem.nodes[2].support = SupportKind::Fixed;
        fem.nodes[3].support = SupportKind::Fixed;
        fem.nodes[4].support = SupportKind::Pin;
        fem.nodes[1].fy = -10.0;
        for member in &mut fem.members {
            member.ea = 1000.0;
            member.ei = 100.0;
        }
        let reference = fem.solve(&model).unwrap();
        let result = calculate(
            &model,
            &fem,
            &ForceMethodRequest {
                hinge_cuts: vec![
                    HingeCut {
                        node_id: "B".into(),
                        separated_rods: vec!["BC".into()],
                    },
                    HingeCut {
                        node_id: "B".into(),
                        separated_rods: vec!["BD".into()],
                    },
                ],
                include_axial: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result.original_redundancy, 4);
        matches_direct_fem(&result, &reference.actual, model.nodes.len());
    }

    #[test]
    fn rejects_support_substitution_that_adds_constraint() {
        assert!(released_directions(SupportKind::Roller, 90.0, SupportKind::Pin, 90.0,).is_err());
    }
}

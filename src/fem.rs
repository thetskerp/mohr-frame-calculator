//! Линейный МКЭ плоской рамы: элемент Эйлера — Бернулли, 3 СС в узле.

use crate::{
    round_for_calculation, Diagram, DiagramKind, FiberSide, Ordinate, PropertyPreset,
    PropertyValue, StructuralModel, SupportDirection, SupportMotion,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SupportKind {
    #[default]
    Free,
    Fixed,
    Pin,
    Roller,
    Guided,
}

impl SupportKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Free => "Нет",
            Self::Fixed => "Жёсткая заделка",
            Self::Pin => "Шарнирно неподвижная",
            Self::Roller => "Шарнирно подвижная",
            Self::Guided => "Скользящая заделка",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FemNode {
    pub id: String,
    pub support: SupportKind,
    /// Угол нормали, по которой запрещено смещение (для ролика и направляющей).
    pub normal_deg: f64,
    pub fx: f64,
    pub fy: f64,
    pub mz: f64,
}
impl FemNode {
    fn blank(id: String) -> Self {
        Self {
            id,
            support: SupportKind::Free,
            normal_deg: 90.0,
            fx: 0.0,
            fy: 0.0,
            mz: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PointLoad {
    pub xi: f64,
    pub fx: f64,
    pub fy: f64,
    pub mz: f64,
}
impl Default for PointLoad {
    fn default() -> Self {
        Self {
            xi: 0.5,
            fx: 0.0,
            fy: 0.0,
            mz: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FemMember {
    pub id: String,
    pub start_id: String,
    pub end_id: String,
    /// Необязательные численные EA и EI. Нули выбирают расчёт усилий
    /// статически определимой рамы без задания жёсткостей.
    pub ea: f64,
    pub ei: f64,
    /// Равномерные нагрузки в глобальных X, Y.
    pub qx: f64,
    pub qy: f64,
    #[serde(default)]
    pub point_loads: Vec<PointLoad>,
}
impl FemMember {
    fn blank(id: String, start_id: String, end_id: String) -> Self {
        Self {
            id,
            start_id,
            end_id,
            ea: 0.0,
            ei: 0.0,
            qx: 0.0,
            qy: 0.0,
            point_loads: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitSelection {
    pub x: bool,
    pub y: bool,
    pub rotation: bool,
}
impl Default for UnitSelection {
    fn default() -> Self {
        Self {
            x: true,
            y: true,
            rotation: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct FemProject {
    pub nodes: Vec<FemNode>,
    pub members: Vec<FemMember>,
    #[serde(default)]
    pub units: UnitSelection,
    #[serde(default)]
    pub target_node_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitComponent {
    X,
    Y,
    Rotation,
}
impl UnitComponent {
    pub fn label(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Rotation => "φ",
        }
    }
    fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Rotation => 2,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FemResult {
    pub actual: LoadCaseResult,
    pub units: Vec<UnitResult>,
    pub total_dof: usize,
    pub constraints: usize,
    pub stiffness_mode: StiffnessMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StiffnessMode {
    /// Полная матрица жёсткости с заданными численными EA и EI.
    Numeric,
    /// Общий E₀ не задан: усилия рассчитаны по kₑA и kₑI, а
    /// перемещения являются коэффициентами при 1/E₀.
    Relative,
    /// Усилия статически определимой рамы; масштаб жёсткости не влияет на них.
    Determinate,
}
#[derive(Debug, Clone)]
pub struct UnitResult {
    pub component: UnitComponent,
    pub result: LoadCaseResult,
}
#[derive(Debug, Clone)]
pub struct LoadCaseResult {
    pub displacements: Vec<[f64; 3]>,
    pub reactions: Vec<[f64; 3]>,
    pub members: Vec<MemberResult>,
}
#[derive(Debug, Clone, Copy)]
pub struct SectionForces {
    pub n: f64,
    pub q: f64,
    pub m: f64,
}
#[derive(Debug, Clone)]
pub struct MemberResult {
    pub length: f64,
    pub end_forces: [f64; 6],
    pub qx_local: f64,
    pub qy_local: f64,
    pub point_loads_local: Vec<PointLoad>,
}

impl FemResult {
    /// Опорные связи и реакции единичных систем для кинематического расчёта.
    /// Существующие смещения сохраняются при повторном решении МКЭ.
    pub fn kinematic_supports(
        &self,
        model: &StructuralModel,
        input: &FemProject,
    ) -> Result<Vec<SupportMotion>, String> {
        let find = |component| {
            self.units
                .iter()
                .find(|u| u.component == component)
                .map(|u| &u.result)
        };
        let x = find(UnitComponent::X);
        let y = find(UnitComponent::Y);
        let rotation = find(UnitComponent::Rotation);
        let mut supports = Vec::new();
        for (node, data) in input.nodes.iter().enumerate() {
            let mut directions = Vec::new();
            match data.support {
                SupportKind::Free => {}
                SupportKind::Fixed => directions.extend([
                    SupportDirection::Horizontal,
                    SupportDirection::Vertical,
                    SupportDirection::Rotation,
                ]),
                SupportKind::Pin => {
                    directions.extend([SupportDirection::Horizontal, SupportDirection::Vertical])
                }
                SupportKind::Roller | SupportKind::Guided => {
                    let angle = data.normal_deg.to_radians();
                    let direction = if angle.sin().abs() < 1e-10 {
                        SupportDirection::Horizontal
                    } else if angle.cos().abs() < 1e-10 {
                        SupportDirection::Vertical
                    } else {
                        SupportDirection::Normal
                    };
                    directions.push(direction);
                    if data.support == SupportKind::Guided {
                        directions.push(SupportDirection::Rotation);
                    }
                }
            }
            for direction in directions {
                let angle = data.normal_deg.to_radians();
                let projection = |case: &LoadCaseResult| {
                    let r = case.reactions[node];
                    match direction {
                        SupportDirection::Horizontal => r[0],
                        SupportDirection::Vertical => r[1],
                        SupportDirection::Rotation => r[2],
                        SupportDirection::Normal => r[0] * angle.cos() + r[1] * angle.sin(),
                    }
                };
                let displacement = model
                    .supports
                    .iter()
                    .find(|old| {
                        old.node == node
                            && old.direction == direction
                            && (direction != SupportDirection::Normal
                                || (old.normal_deg - data.normal_deg).abs() < 1e-9)
                    })
                    .map_or(0.0, |old| old.displacement);
                supports.push(SupportMotion {
                    node,
                    direction,
                    normal_deg: data.normal_deg,
                    displacement,
                    unit_x_reaction: x.map_or(0.0, projection),
                    unit_y_reaction: y.map_or(0.0, projection),
                    unit_rotation_reaction: rotation.map_or(0.0, projection),
                });
            }
        }
        Ok(supports)
    }

    /// Округление выполняется после решения СЛАУ, перед передачей в метод Мора.
    /// Исходные нагрузки, EA, EI и сохранённый результат МКЭ не меняются.
    pub fn apply_to_model_with_rounding(
        &self,
        model: &StructuralModel,
        input: &FemProject,
        decimals: Option<u8>,
    ) -> Result<StructuralModel, String> {
        let Some(decimals) = decimals else {
            return self.apply_to_model(model, input);
        };
        let mut rounded = self.clone();
        for case in std::iter::once(&mut rounded.actual)
            .chain(rounded.units.iter_mut().map(|unit| &mut unit.result))
        {
            for reaction in &mut case.reactions {
                for value in reaction {
                    *value = round_for_calculation(*value, Some(decimals));
                }
            }
            for member in &mut case.members {
                for value in &mut member.end_forces {
                    *value = round_for_calculation(*value, Some(decimals));
                }
            }
        }
        let mut updated = rounded.apply_to_model(model, input)?;
        // Кинематический расчёт округляет произведения R·c до 0,00001.
        // Реакции единичных систем нельзя предварительно обрезать до общей
        // точности эпюр (обычно 0,01), иначе малые перемещения теряются.
        updated.supports = self.kinematic_supports(model, input)?;
        Ok(updated)
    }

    /// Передаёт эпюры в ручной метод Мора без изменения исходной модели при ошибке.
    /// Одна `Diagram` не хранит скачки от силы внутри стержня: для них передача
    /// запрещена, хотя самостоятельный МКЭ их рассчитывает и рисует.
    pub fn apply_to_model(
        &self,
        model: &StructuralModel,
        input: &FemProject,
    ) -> Result<StructuralModel, String> {
        if input.members.iter().any(|m| !m.point_loads.is_empty()) {
            return Err("Передача эпюр со сосредоточенной нагрузкой внутри стержня пока недоступна: ручной формат хранит одну функцию на стержень".into());
        }
        let find = |component| {
            self.units
                .iter()
                .find(|u| u.component == component)
                .map(|u| &u.result)
        };
        let x = find(UnitComponent::X);
        let y = find(UnitComponent::Y);
        let target_index = model
            .nodes
            .iter()
            .position(|n| n.id == input.target_node_id)
            .ok_or("Искомая точка МКЭ не найдена в раме")?;
        let rotation = find(UnitComponent::Rotation);
        let mut updated = model.clone();
        updated.target_node = target_index;
        for (i, rod) in updated.rods.iter_mut().enumerate() {
            let reverse = model.local_axis_starts_at_end(rod)?;
            let stored = |member: &MemberResult| {
                if reverse {
                    member.reversed()
                } else {
                    member.clone()
                }
            };
            let actual = stored(&self.actual.members[i]);
            rod.load_diagram = moment_diagram(&actual)?;
            rod.normal_diagram = linear_diagram(actual.at(0.0).n, actual.at(actual.length).n)?;
            rod.shear_diagram = linear_diagram(actual.at(0.0).q, actual.at(actual.length).q)?;
            for (case, m, n) in [
                (
                    x.map(|result| &result.members[i]),
                    &mut rod.unit_x_diagram,
                    &mut rod.unit_normal_x_diagram,
                ),
                (
                    y.map(|result| &result.members[i]),
                    &mut rod.unit_y_diagram,
                    &mut rod.unit_normal_y_diagram,
                ),
                (
                    rotation.map(|result| &result.members[i]),
                    &mut rod.unit_rotation_diagram,
                    &mut rod.unit_normal_rotation_diagram,
                ),
            ] {
                if let Some(case) = case {
                    let case = stored(case);
                    *m = moment_diagram(&case)?;
                    *n = linear_diagram(case.at(0.0).n, case.at(case.length).n)?;
                } else {
                    *m = Diagram::default();
                    *n = Diagram::default();
                }
            }
            if self.stiffness_mode == StiffnessMode::Numeric
                && rod.rigidity_preset_id.is_none()
                && rod.stiffness_preset_id.is_none()
            {
                let ei = model
                    .effective_member_ei(&model.rods[i], input.members[i].ei)?
                    .0;
                let id = if let Some(p) = updated.rigidity_presets.iter().find(|p| {
                    p.value.numeric
                        && p.value
                            .numeric_value()
                            .is_some_and(|v| (v - ei).abs() <= 1e-9 * ei.max(1.0))
                }) {
                    p.id
                } else {
                    let id = updated
                        .rigidity_presets
                        .iter()
                        .map(|p| p.id)
                        .max()
                        .unwrap_or(0)
                        + 1;
                    updated.rigidity_presets.push(PropertyPreset {
                        id,
                        name: format!("EI МКЭ {id}"),
                        value: PropertyValue::from_number(ei),
                    });
                    id
                };
                rod.rigidity_preset_id = Some(id);
            }
        }
        updated.supports = self.kinematic_supports(model, input)?;
        updated.validate()?;
        Ok(updated)
    }
}

fn linear_diagram(left: f64, right: f64) -> Result<Diagram, String> {
    Diagram::new(
        DiagramKind::Linear,
        Ordinate::from_signed(left)?,
        Ordinate::from_signed(right)?,
        None,
        None,
        false,
    )
}

fn moment_diagram(member: &MemberResult) -> Result<Diagram, String> {
    let left = Ordinate::from_signed(member.at(0.0).m)?;
    let right = Ordinate::from_signed(member.at(member.length).m)?;
    if member.qy_local.abs() < 1e-12 {
        return Diagram::new(DiagramKind::Linear, left, right, None, None, false);
    }
    let side = if member.qy_local < 0.0 {
        FiberSide::LowerOrRight
    } else {
        FiberSide::UpperOrLeft
    };
    let vertex = -member.end_forces[1] / member.qy_local;
    Diagram::new(
        DiagramKind::Parabolic,
        left,
        right,
        Some(member.qy_local.abs()),
        Some(side),
        vertex > 0.0 && vertex < member.length,
    )
}
impl MemberResult {
    /// Меняет начало местной X на другой физический конец стержня.
    /// Нагрузки и узловые силы остаются приложенными в тех же местах.
    pub fn reversed(&self) -> Self {
        let f = self.end_forces;
        Self {
            length: self.length,
            end_forces: [-f[3], -f[4], f[5], -f[0], -f[1], f[2]],
            qx_local: -self.qx_local,
            qy_local: -self.qy_local,
            point_loads_local: self
                .point_loads_local
                .iter()
                .rev()
                .map(|p| PointLoad {
                    xi: 1.0 - p.xi,
                    fx: -p.fx,
                    fy: -p.fy,
                    mz: p.mz,
                })
                .collect(),
        }
    }

    /// Усилия в сечении по равновесию левой части стержня.
    pub fn at(&self, x: f64) -> SectionForces {
        let x = x.clamp(0.0, self.length);
        let mut n = -self.end_forces[0] - self.qx_local * x;
        let mut q = self.end_forces[1] + self.qy_local * x;
        let mut m = -self.end_forces[2] + self.end_forces[1] * x + self.qy_local * x * x / 2.0;
        for p in &self.point_loads_local {
            let a = p.xi * self.length;
            if x + 1e-10 >= a {
                n -= p.fx;
                q += p.fy;
                m += p.fy * (x - a) - p.mz;
            }
        }
        SectionForces { n, q, m }
    }

    /// Формулы эпюр в локальной координате x, 0 ≤ x ≤ L. H(x−a) равна
    /// нулю слева от сосредоточенного воздействия и единице справа.
    pub fn calculation_formulas(&self) -> [String; 3] {
        let number = crate::format_number;
        let mut n = format!(
            "N(x) = −({}) − ({})·x",
            number(self.end_forces[0]),
            number(self.qx_local)
        );
        let mut q = format!(
            "Q(x) = ({}) + ({})·x",
            number(self.end_forces[1]),
            number(self.qy_local)
        );
        let mut m = format!(
            "M(x) = −({}) + ({})·x + ({})·x²/2",
            number(self.end_forces[2]),
            number(self.end_forces[1]),
            number(self.qy_local)
        );
        for p in &self.point_loads_local {
            let a = number(p.xi * self.length);
            n.push_str(&format!(" − ({})·H(x−{a})", number(p.fx)));
            q.push_str(&format!(" + ({})·H(x−{a})", number(p.fy)));
            m.push_str(&format!(
                " + [({})·(x−{a}) − ({})]·H(x−{a})",
                number(p.fy),
                number(p.mz)
            ));
        }
        [n, q, m]
    }

    /// Характерные сечения, включая обе стороны скачка и внутренние экстремумы M.
    pub fn calculation_samples(&self) -> Vec<(String, SectionForces)> {
        let mut positions = vec![
            (0.0, "0".to_string()),
            (self.length / 2.0, "L/2".to_string()),
            (self.length, "L".to_string()),
        ];
        let mut breaks = vec![0.0, self.length];
        for p in &self.point_loads_local {
            let a = p.xi * self.length;
            breaks.push(a);
            if a > 0.0 && a < self.length {
                let epsilon = self.length.max(1.0) * 1e-8;
                positions.push((
                    (a - epsilon).max(0.0),
                    format!("{}−", crate::format_number(a)),
                ));
                positions.push((a, format!("{}+", crate::format_number(a))));
            }
        }
        if self.qy_local.abs() > 1e-12 {
            breaks.sort_by(f64::total_cmp);
            breaks.dedup_by(|a, b| (*a - *b).abs() < 1e-10);
            for pair in breaks.windows(2) {
                let middle = (pair[0] + pair[1]) / 2.0;
                let x = middle - self.at(middle).q / self.qy_local;
                if x > pair[0] + 1e-9 && x < pair[1] - 1e-9 {
                    positions.push((x, format!("экстремум x={}", crate::format_number(x))));
                }
            }
        }
        positions.sort_by(|a, b| a.0.total_cmp(&b.0));
        positions
            .into_iter()
            .map(|(x, label)| (label, self.at(x)))
            .collect()
    }
}

#[derive(Debug, Clone)]
pub struct NodeReactionStep {
    pub node_id: String,
    pub member_end_forces: [f64; 3],
    pub applied_load: [f64; 3],
    pub reaction: [f64; 3],
}

impl LoadCaseResult {
    /// Узловой баланс: R = сумма концевых усилий стержней − узловая нагрузка.
    pub fn reaction_steps(
        &self,
        model: &StructuralModel,
        input: &FemProject,
        unit: Option<UnitComponent>,
    ) -> Vec<NodeReactionStep> {
        let mut sums = vec![[0.0; 3]; model.nodes.len()];
        for (rod, member) in model.rods.iter().zip(&self.members) {
            let reversed = model.local_axis_starts_at_end(rod).unwrap_or(false);
            let (start, end) = if reversed {
                (rod.end_node, rod.start_node)
            } else {
                (rod.start_node, rod.end_node)
            };
            let a = model.nodes[start].position;
            let b = model.nodes[end].position;
            let c = (b.x - a.x) / member.length;
            let s = (b.y - a.y) / member.length;
            for (node, offset) in [(start, 0), (end, 3)] {
                let f = &member.end_forces;
                sums[node][0] += c * f[offset] - s * f[offset + 1];
                sums[node][1] += s * f[offset] + c * f[offset + 1];
                sums[node][2] += f[offset + 2];
            }
        }
        model
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let applied_load = if let Some(component) = unit {
                    let mut load = [0.0; 3];
                    if node.id == input.target_node_id {
                        load[component.index()] = 1.0;
                    }
                    load
                } else {
                    let load = &input.nodes[index];
                    [load.fx, load.fy, load.mz]
                };
                NodeReactionStep {
                    node_id: node.id.clone(),
                    member_end_forces: sums[index],
                    applied_load,
                    reaction: self.reactions[index],
                }
            })
            .collect()
    }
}

impl FemProject {
    pub fn is_aligned(&self, model: &StructuralModel) -> bool {
        self.nodes.len() == model.nodes.len()
            && self.members.len() == model.rods.len()
            && self
                .nodes
                .iter()
                .zip(&model.nodes)
                .all(|(a, b)| a.id == b.id)
            && self.members.iter().zip(&model.rods).all(|(a, b)| {
                a.id == b.id
                    && model
                        .nodes
                        .get(b.start_node)
                        .is_some_and(|n| a.start_id == n.id)
                    && model
                        .nodes
                        .get(b.end_node)
                        .is_some_and(|n| a.end_id == n.id)
            })
    }

    /// Сопоставление по именам и концам не переносит нагрузки на другой стержень.
    pub fn reconcile(&mut self, model: &StructuralModel) {
        self.nodes = model
            .nodes
            .iter()
            .map(|node| {
                self.nodes
                    .iter()
                    .find(|x| x.id == node.id)
                    .cloned()
                    .unwrap_or_else(|| FemNode::blank(node.id.clone()))
            })
            .collect();
        self.members = model
            .rods
            .iter()
            .map(|rod| {
                let a = model
                    .nodes
                    .get(rod.start_node)
                    .map_or("", |n| n.id.as_str());
                let b = model.nodes.get(rod.end_node).map_or("", |n| n.id.as_str());
                self.members
                    .iter()
                    .find(|x| x.id == rod.id && x.start_id == a && x.end_id == b)
                    .cloned()
                    .or_else(|| {
                        self.members
                            .iter()
                            .find(|x| x.id == rod.id && x.start_id == b && x.end_id == a)
                            .cloned()
                            .map(|mut member| {
                                member.start_id = a.into();
                                member.end_id = b.into();
                                for load in &mut member.point_loads {
                                    load.xi = 1.0 - load.xi;
                                }
                                member
                            })
                    })
                    .unwrap_or_else(|| FemMember::blank(rod.id.clone(), a.into(), b.into()))
            })
            .collect();
        if !model.nodes.iter().any(|n| n.id == self.target_node_id) {
            self.target_node_id = model
                .nodes
                .get(model.target_node)
                .map_or(String::new(), |n| n.id.clone());
        }
    }

    pub fn solve(&self, model: &StructuralModel) -> Result<FemResult, String> {
        self.solve_internal(model, false, &[], true)
    }

    pub(crate) fn solve_for_force_method(
        &self,
        model: &StructuralModel,
    ) -> Result<FemResult, String> {
        self.solve_internal(model, false, &[], false)
    }

    /// Расчёт временной основной системы метода сил. Разрез шарнира создаёт
    /// два разных узла в одной точке, поэтому только здесь допустимы совпадающие
    /// координаты. В пользовательском проекте обычная проверка сохраняется.
    pub fn solve_primary_temporary(&self, model: &StructuralModel) -> Result<FemResult, String> {
        self.solve_internal(model, true, &[], false)
    }

    /// Временная основная система: разрезанный стержень остаётся в списке
    /// для сопоставления эпюр, но не вносит жёсткость и нагрузки в матрицу.
    pub fn solve_primary_without_members(
        &self,
        model: &StructuralModel,
        inactive_members: &[usize],
    ) -> Result<FemResult, String> {
        self.solve_internal(model, true, inactive_members, false)
    }

    fn solve_internal(
        &self,
        model: &StructuralModel,
        allow_coincident_nodes: bool,
        inactive_members: &[usize],
        standalone_fem: bool,
    ) -> Result<FemResult, String> {
        validate_geometry(model, allow_coincident_nodes)?;
        if inactive_members
            .iter()
            .any(|&index| index >= model.rods.len())
        {
            return Err("Разрез ссылается на отсутствующий стержень".into());
        }
        if !self.is_aligned(model) {
            return Err(
                "Геометрия изменилась: обновите модель МКЭ, проверив сохранённые нагрузки".into(),
            );
        }
        for (index, node) in self.nodes.iter().enumerate() {
            if model.is_internal_hinge_node(index)
                && !model.has_rotational_connection(index)
                && (node.mz.abs() > 1e-12
                    || matches!(node.support, SupportKind::Fixed | SupportKind::Guided))
            {
                return Err(format!(
                    "точка {}: все стержни освобождены от момента; узловой момент или закрепление поворота недопустимы",
                    node.id
                ));
            }
        }
        for member in &self.members {
            for (name, value) in [("EA", member.ea), ("EI", member.ei)] {
                if !value.is_finite() || value < 0.0 {
                    return Err(format!(
                        "стержень {}: {name} должно быть неотрицательным конечным числом",
                        member.id
                    ));
                }
            }
        }
        let effective_ei = model
            .rods
            .iter()
            .zip(&self.members)
            .enumerate()
            .map(|(index, (rod, member))| {
                if inactive_members.contains(&index) {
                    Ok((1.0, true))
                } else {
                    let (ei, numeric) = model.effective_member_ei(rod, member.ei)?;
                    // E is in kN/cm² and I in cm⁴; frame lengths are in metres.
                    let has_numeric_i = rod.stiffness_preset_id.is_some_and(|id| {
                        model
                            .stiffness_presets
                            .iter()
                            .any(|preset| preset.id == id && !preset.all_analytical)
                    });
                    let ei = if standalone_fem && has_numeric_i {
                        ei * 1.0e-4
                    } else {
                        ei
                    };
                    Ok((ei, numeric))
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        let effective_ea = model
            .rods
            .iter()
            .zip(&self.members)
            .enumerate()
            .map(|(index, (rod, member))| {
                if inactive_members.contains(&index) {
                    Ok((1.0, true))
                } else {
                    model.effective_member_ea(rod, member.ea)
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        let numeric = model
            .rods
            .iter()
            .zip(&self.members)
            .zip(&effective_ei)
            .zip(&effective_ea)
            .enumerate()
            .all(|(index, (((_, _), ei), ea))| inactive_members.contains(&index) || (ei.1 && ea.1));
        let full_analytical = model.rods.iter().any(|rod| {
            rod.stiffness_preset_id.is_some_and(|id| {
                model
                    .stiffness_presets
                    .iter()
                    .any(|preset| preset.id == id && preset.all_analytical)
            })
        });
        let relative = !numeric
            && !(standalone_fem && full_analytical)
            && model.rods.iter().enumerate().all(|(index, rod)| {
                if inactive_members.contains(&index) {
                    return true;
                }
                rod.stiffness_preset_id.is_some_and(|id| {
                    model
                        .stiffness_presets
                        .iter()
                        .any(|preset| preset.id == id && !preset.e.numeric)
                })
            });
        let stiffness_mode = if numeric {
            StiffnessMode::Numeric
        } else if relative {
            StiffnessMode::Relative
        } else {
            StiffnessMode::Determinate
        };
        // В статически определимой системе усилия не зависят от жёсткостей.
        // Единичные значения нужны только для решения внутренней СЛАУ МКЭ.
        let mut normalized = self.clone();
        for ((member, ei), ea) in normalized
            .members
            .iter_mut()
            .zip(effective_ei)
            .zip(effective_ea)
        {
            member.ei = ei.0;
            member.ea = ea.0;
            if stiffness_mode == StiffnessMode::Determinate {
                member.ea = 1.0;
            }
        }
        let prepared = Prepared::new(model, &normalized, inactive_members)?;
        let releases = model
            .rods
            .iter()
            .enumerate()
            .filter(|(index, _)| !inactive_members.contains(index))
            .map(|(_, rod)| rod.release_start_moment as isize + rod.release_end_moment as isize)
            .sum::<isize>();
        let frame_rods = model.rods.len() - inactive_members.len();
        // Полностью шарнирный узел не имеет физического общего поворота:
        // его пустая угловая СС исключается из числа СС при подсчёте связей.
        let effective_dof = 3 * model.nodes.len() - prepared.free_rotations.len();
        let redundancy = prepared.physical_constraints as isize + 3 * frame_rods as isize
            - effective_dof as isize
            - releases;
        if stiffness_mode == StiffnessMode::Determinate && redundancy < 0 {
            return Err(
                "рама имеет недостаточно связей для статически определимого расчёта".into(),
            );
        }
        if standalone_fem && redundancy > 0 && !numeric {
            return Err("рама статически неопределима: для МКЭ задайте численные EA/EI; аналитические E/A/I допускаются в методе сил".into());
        }
        let mut actual = prepared.solve_case(self, None)?;
        if stiffness_mode == StiffnessMode::Determinate && redundancy > 0 {
            return Err(format!(
                "рама статически неопределима (лишних связей/контуров: {redundancy}); задайте численные EA/EI либо наборы E/A/I с общим аналитическим E₀ на всех рамных стержнях"
            ));
        }
        let target = model
            .nodes
            .iter()
            .position(|n| n.id == self.target_node_id)
            .ok_or("Выберите точку для единичных эпюр")?;
        if model.is_internal_hinge_node(target)
            && !model.has_rotational_connection(target)
            && self.units.rotation
        {
            return Err("внутренний шарнир не имеет общего поворота: снимите галочку единичного момента φ или выберите другую точку".into());
        }
        let mut units = Vec::new();
        for (enabled, component) in [
            (self.units.x, UnitComponent::X),
            (self.units.y, UnitComponent::Y),
            (self.units.rotation, UnitComponent::Rotation),
        ] {
            if enabled {
                units.push(UnitResult {
                    component,
                    result: prepared.solve_case(self, Some((target, component)))?,
                });
            }
        }
        // Матрица собирается в порядке сохранённых концов; представление
        // усилий переводится в устойчивые местные оси после решения СЛАУ.
        for (index, rod) in model.rods.iter().enumerate() {
            if model.local_axis_starts_at_end(rod)? {
                actual.members[index] = actual.members[index].reversed();
                for unit in &mut units {
                    unit.result.members[index] = unit.result.members[index].reversed();
                }
            }
        }
        Ok(FemResult {
            actual,
            units,
            total_dof: model.nodes.len() * 3,
            constraints: prepared.physical_constraints,
            stiffness_mode,
        })
    }
}

fn validate_geometry(model: &StructuralModel, allow_coincident_nodes: bool) -> Result<(), String> {
    if model.nodes.len() < 2 || model.rods.is_empty() {
        return Err("Для МКЭ нужны как минимум два узла и один стержень".into());
    }
    for node in &model.nodes {
        if node.id.trim().is_empty() || !node.position.x.is_finite() || !node.position.y.is_finite()
        {
            return Err("Имя и координаты каждого узла должны быть корректными".into());
        }
    }
    for rod in &model.rods {
        if rod.id.trim().is_empty()
            || rod.start_node >= model.nodes.len()
            || rod.end_node >= model.nodes.len()
            || rod.start_node == rod.end_node
        {
            return Err(format!("стержень {}: некорректные концы", rod.id));
        }
        let a = model.nodes[rod.start_node].position;
        let b = model.nodes[rod.end_node].position;
        if (b.x - a.x).hypot(b.y - a.y) <= 1e-10 {
            return Err(format!("стержень {} имеет нулевую длину", rod.id));
        }
    }
    if allow_coincident_nodes {
        model.validate_for_loading()?;
        for (index, node) in model.nodes.iter().enumerate() {
            if model.nodes[..index]
                .iter()
                .any(|earlier| earlier.id.trim().eq_ignore_ascii_case(node.id.trim()))
            {
                return Err(format!("название точки '{}' повторяется", node.id));
            }
        }
        Ok(())
    } else {
        model.validate_unique_geometry()?;
        model.validate_hinges()
    }
}

struct Element {
    active: bool,
    dofs: [usize; 6],
    length: f64,
    c: f64,
    s: f64,
    k_full: [[f64; 6]; 6],
    k_local: [[f64; 6]; 6],
    release_start_moment: bool,
    release_end_moment: bool,
}
struct Prepared {
    n: usize,
    k: Vec<f64>,
    elements: Vec<Element>,
    constraints: Vec<Vec<f64>>,
    physical_constraints: usize,
    free_rotations: Vec<usize>,
}

fn rotation(local: usize, global: usize, c: f64, s: f64) -> f64 {
    if local / 3 != global / 3 {
        return 0.0;
    }
    match (local % 3, global % 3) {
        (0, 0) => c,
        (0, 1) => s,
        (1, 0) => -s,
        (1, 1) => c,
        (2, 2) => 1.0,
        _ => 0.0,
    }
}

fn local_stiffness(ea: f64, ei: f64, l: f64) -> [[f64; 6]; 6] {
    let a = ea / l;
    let b = 12.0 * ei / l.powi(3);
    let c = 6.0 * ei / l.powi(2);
    let d = 4.0 * ei / l;
    let e = 2.0 * ei / l;
    [
        [a, 0.0, 0.0, -a, 0.0, 0.0],
        [0.0, b, c, 0.0, -b, c],
        [0.0, c, d, 0.0, -c, e],
        [-a, 0.0, 0.0, a, 0.0, 0.0],
        [0.0, -b, -c, 0.0, b, -c],
        [0.0, c, e, 0.0, -c, d],
    ]
}

/// Исключает свободный поворот конца из локальной матрицы и вектора
/// эквивалентных нагрузок. Осевые и поперечные степени свободы сохраняются.
fn condense_moment_releases(
    mut k: [[f64; 6]; 6],
    mut f: [f64; 6],
    start: bool,
    end: bool,
) -> ([[f64; 6]; 6], [f64; 6]) {
    for (released, r) in [(start, 2), (end, 5)] {
        if !released {
            continue;
        }
        let pivot = k[r][r];
        let pivot_row = k[r];
        for (i, row) in k.iter_mut().enumerate() {
            if i == r {
                continue;
            }
            let factor = row[r] / pivot;
            f[i] -= factor * f[r];
            for (j, value) in row.iter_mut().enumerate() {
                if j != r {
                    *value -= factor * pivot_row[j];
                }
            }
        }
        for row in &mut k {
            row[r] = 0.0;
        }
        k[r] = [0.0; 6];
        f[r] = 0.0;
    }
    (k, f)
}

fn solve_linear(mut a: Vec<f64>, mut b: Vec<f64>, n: usize) -> Result<Vec<f64>, ()> {
    let max = a.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    if max == 0.0 || !max.is_finite() {
        return Err(());
    }
    for p in 0..n {
        let pivot = (p..n)
            .max_by(|&i, &j| a[i * n + p].abs().total_cmp(&a[j * n + p].abs()))
            .unwrap();
        if a[pivot * n + p].abs() <= max * 1e-12 {
            return Err(());
        }
        if pivot != p {
            for col in 0..n {
                a.swap(p * n + col, pivot * n + col);
            }
            b.swap(p, pivot);
        }
        for row in p + 1..n {
            let t = a[row * n + p] / a[p * n + p];
            a[row * n + p] = 0.0;
            for col in p + 1..n {
                a[row * n + col] -= t * a[p * n + col];
            }
            b[row] -= t * b[p];
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        x[i] = (b[i] - (i + 1..n).map(|j| a[i * n + j] * x[j]).sum::<f64>()) / a[i * n + i];
    }
    x.iter().all(|v| v.is_finite()).then_some(x).ok_or(())
}

impl Prepared {
    fn new(
        model: &StructuralModel,
        input: &FemProject,
        inactive_members: &[usize],
    ) -> Result<Self, String> {
        let n = model.nodes.len() * 3;
        let mut k = vec![0.0; n * n];
        let mut elements = Vec::new();
        for (index, (rod, member)) in model.rods.iter().zip(&input.members).enumerate() {
            let active = !inactive_members.contains(&index);
            if active {
                for (name, value) in [("EA", member.ea), ("EI", member.ei)] {
                    if !value.is_finite() || value <= 0.0 {
                        return Err(format!(
                            "стержень {}: задайте положительное числовое {name}",
                            rod.id
                        ));
                    }
                }
            }
            let a = model.nodes[rod.start_node].position;
            let b = model.nodes[rod.end_node].position;
            let length = (b.x - a.x).hypot(b.y - a.y);
            if length <= 1e-10 {
                return Err(format!("стержень {} имеет нулевую длину", rod.id));
            }
            let c = (b.x - a.x) / length;
            let s = (b.y - a.y) / length;
            let k_full = if active {
                local_stiffness(member.ea, member.ei, length)
            } else {
                [[0.0; 6]; 6]
            };
            let (kl, _) = if active {
                condense_moment_releases(
                    k_full,
                    [0.0; 6],
                    rod.release_start_moment,
                    rod.release_end_moment,
                )
            } else {
                (k_full, [0.0; 6])
            };
            let dofs = [
                rod.start_node * 3,
                rod.start_node * 3 + 1,
                rod.start_node * 3 + 2,
                rod.end_node * 3,
                rod.end_node * 3 + 1,
                rod.end_node * 3 + 2,
            ];
            for i in 0..6 {
                for j in 0..6 {
                    let mut entry = 0.0;
                    for (p, row) in kl.iter().enumerate() {
                        for (q, value) in row.iter().enumerate() {
                            entry += rotation(p, i, c, s) * value * rotation(q, j, c, s);
                        }
                    }
                    k[dofs[i] * n + dofs[j]] += entry;
                }
            }
            elements.push(Element {
                active,
                dofs,
                length,
                c,
                s,
                k_full,
                k_local: kl,
                release_start_moment: rod.release_start_moment,
                release_end_moment: rod.release_end_moment,
            });
        }
        let mut constraints = Vec::new();
        for (index, node) in input.nodes.iter().enumerate() {
            if !node.normal_deg.is_finite() {
                return Err(format!("узел {}: угол нормали некорректен", node.id));
            }
            let mut add = |x: f64, y: f64, phi: f64| {
                let mut row = vec![0.0; n];
                row[index * 3] = x;
                row[index * 3 + 1] = y;
                row[index * 3 + 2] = phi;
                constraints.push(row);
            };
            let angle = node.normal_deg.to_radians();
            match node.support {
                SupportKind::Free => (),
                SupportKind::Fixed => {
                    add(1.0, 0.0, 0.0);
                    add(0.0, 1.0, 0.0);
                    add(0.0, 0.0, 1.0);
                }
                SupportKind::Pin => {
                    add(1.0, 0.0, 0.0);
                    add(0.0, 1.0, 0.0);
                }
                SupportKind::Roller => add(angle.cos(), angle.sin(), 0.0),
                SupportKind::Guided => {
                    add(angle.cos(), angle.sin(), 0.0);
                    add(0.0, 0.0, 1.0);
                }
            }
        }
        if constraints.is_empty() {
            return Err("Рама не закреплена: отсутствуют опорные связи".into());
        }
        let physical_constraints = constraints.len();
        // Если все примыкающие концы освобождены, узловой угол не входит в
        // энергию деформации. Фиксируем только эту пустую степень свободы,
        // не считая её опорой и не приписывая ей физическую реакцию.
        let free_rotations = (0..model.nodes.len())
            .filter(|&node| {
                model.is_internal_hinge_node(node) && !model.has_rotational_connection(node)
            })
            .collect::<Vec<_>>();
        for &node in &free_rotations {
            let mut row = vec![0.0; n];
            row[node * 3 + 2] = 1.0;
            constraints.push(row);
        }
        Ok(Self {
            n,
            k,
            elements,
            constraints,
            physical_constraints,
            free_rotations,
        })
    }

    fn solve_case(
        &self,
        input: &FemProject,
        unit: Option<(usize, UnitComponent)>,
    ) -> Result<LoadCaseResult, String> {
        let mut f = vec![0.0; self.n];
        if let Some((node, component)) = unit {
            f[node * 3 + component.index()] = 1.0;
        } else {
            for (i, node) in input.nodes.iter().enumerate() {
                for (j, value) in [node.fx, node.fy, node.mz].into_iter().enumerate() {
                    if !value.is_finite() {
                        return Err(format!("узел {}: нагрузка должна быть конечной", node.id));
                    }
                    f[i * 3 + j] += value;
                }
            }
        }
        let mut local_loads = Vec::new();
        for (element, member) in self.elements.iter().zip(&input.members) {
            if !element.active {
                local_loads.push(([0.0; 6], 0.0, 0.0, Vec::new()));
                continue;
            }
            let mut fe = [0.0; 6];
            let mut points = Vec::new();
            let (qx, qy) = if unit.is_some() {
                (0.0, 0.0)
            } else {
                if !member.qx.is_finite() || !member.qy.is_finite() {
                    return Err(format!(
                        "стержень {}: распределённая нагрузка некорректна",
                        member.id
                    ));
                }
                (
                    element.c * member.qx + element.s * member.qy,
                    -element.s * member.qx + element.c * member.qy,
                )
            };
            let l = element.length;
            fe[0] += qx * l / 2.0;
            fe[3] += qx * l / 2.0;
            fe[1] += qy * l / 2.0;
            fe[4] += qy * l / 2.0;
            fe[2] += qy * l * l / 12.0;
            fe[5] -= qy * l * l / 12.0;
            if unit.is_none() {
                for p in &member.point_loads {
                    if !p.xi.is_finite()
                        || !(0.0..=1.0).contains(&p.xi)
                        || ![p.fx, p.fy, p.mz].iter().all(|v| v.is_finite())
                    {
                        return Err(format!(
                            "стержень {}: сосредоточенная нагрузка некорректна",
                            member.id
                        ));
                    }
                    let fx = element.c * p.fx + element.s * p.fy;
                    let fy = -element.s * p.fx + element.c * p.fy;
                    let r = p.xi;
                    let r2 = r * r;
                    let r3 = r2 * r;
                    fe[0] += fx * (1.0 - r);
                    fe[3] += fx * r;
                    fe[1] += fy * (1.0 - 3.0 * r2 + 2.0 * r3) + p.mz * (-6.0 * r + 6.0 * r2) / l;
                    fe[2] += fy * l * (r - 2.0 * r2 + r3) + p.mz * (1.0 - 4.0 * r + 3.0 * r2);
                    fe[4] += fy * (3.0 * r2 - 2.0 * r3) + p.mz * (6.0 * r - 6.0 * r2) / l;
                    fe[5] += fy * l * (-r2 + r3) + p.mz * (-2.0 * r + 3.0 * r2);
                    points.push(PointLoad {
                        xi: r,
                        fx,
                        fy,
                        mz: p.mz,
                    });
                }
            }
            let (_, fe) = condense_moment_releases(
                element.k_full,
                fe,
                element.release_start_moment,
                element.release_end_moment,
            );
            for i in 0..6 {
                let mut value = 0.0;
                for (j, local) in fe.iter().enumerate() {
                    value += rotation(j, i, element.c, element.s) * local;
                }
                f[element.dofs[i]] += value;
            }
            local_loads.push((fe, qx, qy, points));
        }
        // Множители Лагранжа позволяют задавать наклонную нормаль ролика без
        // искусственного штрафного коэффициента жёсткости.
        let size = self.n + self.constraints.len();
        let mut a = vec![0.0; size * size];
        let mut rhs = vec![0.0; size];
        for i in 0..self.n {
            rhs[i] = f[i];
            for j in 0..self.n {
                a[i * size + j] = self.k[i * self.n + j];
            }
        }
        for (r, row) in self.constraints.iter().enumerate() {
            for i in 0..self.n {
                a[i * size + self.n + r] = row[i];
                a[(self.n + r) * size + i] = row[i];
            }
        }
        // Масштабирование конгруэнцией приводит жёсткости и связи к близкому
        // порядку величины. Без него реальное EA ~ 10¹¹ делает опорные
        // коэффициенты порядка единицы ложной «вырожденностью».
        let mut scales = vec![1.0; size];
        for (i, scale) in scales.iter_mut().enumerate().take(self.n) {
            *scale = self.k[i * self.n + i].abs().sqrt().max(1e-30);
        }
        for (r, row) in self.constraints.iter().enumerate() {
            let characteristic = (0..self.n)
                .map(|i| row[i] * row[i] * self.k[i * self.n + i].abs())
                .sum::<f64>();
            scales[self.n + r] = 1.0 / characteristic.sqrt().max(1e-30);
        }
        for i in 0..size {
            rhs[i] /= scales[i];
            for j in 0..size {
                a[i * size + j] /= scales[i] * scales[j];
            }
        }
        let mut solved=solve_linear(a,rhs,size).map_err(|_|"Рама геометрически изменяема или связи зависимы: матрица МКЭ вырождена. Проверьте закрепления и соединения".to_string())?;
        for i in 0..size {
            solved[i] /= scales[i];
        }
        let d = &solved[..self.n];
        let mut reactions = (0..self.n)
            .map(|i| {
                (0..self.n)
                    .map(|j| self.k[i * self.n + j] * d[j])
                    .sum::<f64>()
                    - f[i]
            })
            .collect::<Vec<_>>();
        for &node in &self.free_rotations {
            reactions[node * 3 + 2] = 0.0;
        }
        let displacements = d.as_chunks::<3>().0.to_vec();
        let reactions = reactions.as_chunks::<3>().0.to_vec();
        let members = self
            .elements
            .iter()
            .zip(local_loads)
            .map(|(e, (fe, qx, qy, points))| {
                let mut dl = [0.0; 6];
                for (i, value) in dl.iter_mut().enumerate() {
                    for j in 0..6 {
                        *value += rotation(i, j, e.c, e.s) * d[e.dofs[j]];
                    }
                }
                let mut end_forces = [0.0; 6];
                for i in 0..6 {
                    end_forces[i] = (0..6).map(|j| e.k_local[i][j] * dl[j]).sum::<f64>() - fe[i];
                }
                MemberResult {
                    length: e.length,
                    end_forces,
                    qx_local: qx,
                    qy_local: qy,
                    point_loads_local: points,
                }
            })
            .collect();
        Ok(LoadCaseResult {
            displacements,
            reactions,
            members,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Node, Point, PropertyValue, Rod, StiffnessPreset};

    #[test]
    fn eai_catalog_matches_legacy_stiffness_and_shared_symbolic_base() {
        let (mut model, mut input) = beam(4.0);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].support = SupportKind::Fixed;
        input.members[0].qy = -5.0;
        let e = 12_000.0;
        let area = 1_600.0;
        let inertia = 213_333.33;
        input.members[0].ea = e * area;
        input.members[0].ei = e * inertia * 1.0e-4;
        let legacy = input.solve(&model).unwrap();
        model.stiffness_presets.push(StiffnessPreset {
            id: 1,
            name: "EAI".into(),
            e: PropertyValue::from_number(e),
            area,
            inertia,
            all_analytical: false,
        });
        model.rods[0].stiffness_preset_id = Some(1);
        input.members[0].ea = 0.0;
        input.members[0].ei = 0.0;
        let numeric = input.solve(&model).unwrap();
        assert_eq!(numeric.stiffness_mode, StiffnessMode::Numeric);
        for (old, new) in legacy.actual.members[0]
            .end_forces
            .iter()
            .zip(numeric.actual.members[0].end_forces)
        {
            near(*old, new);
        }
        model.stiffness_presets[0].e = PropertyValue::default();
        assert!(input.solve(&model).unwrap_err().contains("численные EA/EI"));
        assert!(input.members[0].ea == 0.0 && input.members[0].ei == 0.0);
    }

    #[test]
    fn numeric_eai_fem_matches_reference_indeterminate_frame() {
        let positions = [
            (0.0, 0.0),
            (6.0, 0.0),
            (12.0, 0.0),
            (0.0, 3.0),
            (0.0, 9.0),
            (6.0, 9.0),
            (6.0, 3.0),
        ];
        let names = ["A", "B", "C", "D", "E", "F", "G"];
        let mut model = StructuralModel {
            nodes: positions
                .into_iter()
                .zip(names)
                .map(|((x, y), id)| Node {
                    id: id.into(),
                    position: Point { x, y },
                })
                .collect(),
            rods: [(0, 3), (3, 4), (4, 5), (5, 6), (6, 1), (1, 2), (3, 6)]
                .into_iter()
                .enumerate()
                .map(|(index, (a, b))| Rod::blank(format!("R{index}"), a, b))
                .collect(),
            target_node: 0,
            ..Default::default()
        };
        model.stiffness_presets = vec![
            StiffnessPreset {
                id: 1,
                name: "vertical".into(),
                e: PropertyValue::from_number(12_000.0),
                area: 1_600.0,
                inertia: 213_333.33,
                all_analytical: false,
            },
            StiffnessPreset {
                id: 2,
                name: "horizontal".into(),
                e: PropertyValue::from_number(8_000.0),
                area: 1_600.0,
                inertia: 213_333.33,
                all_analytical: false,
            },
        ];
        for (index, rod) in model.rods.iter_mut().enumerate() {
            rod.stiffness_preset_id = Some(if [2, 5, 6].contains(&index) { 2 } else { 1 });
        }
        model.rods[6].release_start_moment = true;
        model.rods[6].release_end_moment = true;
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.nodes[0].support = SupportKind::Pin;
        input.nodes[1].support = SupportKind::Roller;
        input.nodes[2].support = SupportKind::Roller;
        input.nodes[3].fx = 9.0;
        input.nodes[5].mz = 12.0;
        input.members[5].qy = -2.0;
        let result = input.solve(&model).unwrap();
        assert_eq!(result.stiffness_mode, StiffnessMode::Numeric);
        assert!((result.actual.members[1].at(6.0).m - 4.8769).abs() < 0.01);
        assert!((result.actual.members[2].at(6.0).m + 5.9567).abs() < 0.01);
        assert!((result.actual.members[3].at(0.0).m + 17.9567).abs() < 0.01);
        assert!((result.actual.members[4].at(0.0).m - 4.1664).abs() < 0.01);
    }

    fn beam(length: f64) -> (StructuralModel, FemProject) {
        let model = StructuralModel {
            nodes: vec![
                Node {
                    id: "A".into(),
                    position: Point { x: 0.0, y: 0.0 },
                },
                Node {
                    id: "B".into(),
                    position: Point { x: length, y: 0.0 },
                },
            ],
            rods: vec![Rod::blank("AB".into(), 0, 1)],
            target_node: 1,
            ..Default::default()
        };
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.members[0].ea = 1000.0;
        input.members[0].ei = 10.0;
        (model, input)
    }

    #[test]
    fn double_hinged_member_carries_axial_force_of_both_signs() {
        let positions = [
            (0.0, 0.0),
            (0.0, 1.5),
            (0.0, 3.0),
            (4.0, 3.0),
            (4.0, 1.5),
            (4.0, 0.0),
        ];
        let names = ["A", "D", "B", "C", "E", "F"];
        let mut model = StructuralModel {
            nodes: positions
                .iter()
                .zip(names)
                .map(|(&(x, y), id)| Node {
                    id: id.into(),
                    position: Point { x, y },
                })
                .collect(),
            rods: [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5), (1, 4)]
                .into_iter()
                .enumerate()
                .map(|(i, (a, b))| Rod::blank(format!("R{i}"), a, b))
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
        for member in &mut input.members {
            member.ea = 1000.0;
            member.ei = 100.0;
        }
        input.nodes[1].fx = -10.0;
        input.nodes[4].fx = 10.0;
        let tension = input.solve(&model).unwrap();
        let axial = &tension.actual.members[5];
        assert!(axial.at(2.0).n > 0.0);
        near(axial.at(2.0).q, 0.0);
        near(axial.at(2.0).m, 0.0);
        near(tension.actual.reactions[1][0], 0.0);
        near(tension.actual.reactions[4][0], 0.0);
        tension.apply_to_model(&model, &input).unwrap();

        input.nodes[1].fx = 10.0;
        input.nodes[4].fx = -10.0;
        let compression = input.solve(&model).unwrap();
        assert!(compression.actual.members[5].at(2.0).n < 0.0);
        near(compression.actual.members[5].at(2.0).q, 0.0);
        near(compression.actual.members[5].at(2.0).m, 0.0);
    }

    #[test]
    fn determinate_frame_needs_no_numeric_stiffness_and_keeps_analytical_ei() {
        let (mut model, _) = beam(2.0);
        model.rigidity_presets.push(PropertyPreset {
            id: 1,
            name: "Аналитическая EI".into(),
            value: PropertyValue {
                symbolic_factor: 2.0,
                ..PropertyValue::default()
            },
        });
        model.rods[0].rigidity_preset_id = Some(1);
        let mut input = FemProject::default();
        input.reconcile(&model);
        assert_eq!(input.members[0].ea, 0.0);
        assert_eq!(input.members[0].ei, 0.0);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].fy = -5.0;
        let result = input.solve(&model).unwrap();
        assert_eq!(result.stiffness_mode, StiffnessMode::Determinate);
        near(result.actual.reactions[0][1], 5.0);
        near(result.actual.members[0].at(0.0).m, -10.0);
        let updated = result.apply_to_model(&model, &input).unwrap();
        assert_eq!(updated.rods[0].rigidity_preset_id, Some(1));
        assert!(!updated.rigidity_presets[0].value.numeric);
        near(updated.rigidity_presets[0].value.symbolic_factor, 2.0);
    }

    #[test]
    fn transfer_rounds_for_classroom_mode_without_changing_fem_solution() {
        let (model, mut input) = beam(2.0);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].fy = -5.123;
        let result = input.solve(&model).unwrap();
        near(result.actual.members[0].at(0.0).m, -10.246);
        let rounded = result
            .apply_to_model_with_rounding(&model, &input, Some(2))
            .unwrap();
        near(rounded.rods[0].load_diagram.left_value(), -10.25);
        near(result.actual.members[0].at(0.0).m, -10.246);
    }

    #[test]
    fn indeterminate_frame_without_stiffness_is_rejected() {
        let (model, mut input) = beam(2.0);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].support = SupportKind::Fixed;
        input.members[0].ea = 0.0;
        input.members[0].ei = 0.0;
        assert!(input
            .solve(&model)
            .unwrap_err()
            .contains("статически неопределима"));
    }

    #[test]
    fn determinate_reactions_match_numeric_stiffness_result() {
        let (model, mut input) = beam(4.0);
        input.nodes[0].support = SupportKind::Pin;
        input.nodes[1].support = SupportKind::Roller;
        input.members[0].qy = -5.0;
        let numeric = input.solve(&model).unwrap();
        input.members[0].ea = 0.0;
        input.members[0].ei = 0.0;
        let analytical = input.solve(&model).unwrap();
        assert_eq!(analytical.stiffness_mode, StiffnessMode::Determinate);
        for (a, b) in analytical
            .actual
            .reactions
            .iter()
            .zip(numeric.actual.reactions.iter())
        {
            for (actual, expected) in a.iter().zip(b) {
                near(*actual, *expected);
            }
        }
        near(analytical.actual.members[0].at(2.0).m, 10.0);
        near(analytical.actual.members[0].at(0.0).q, 10.0);
        near(analytical.actual.members[0].at(2.0).q, 0.0);
        near(analytical.actual.members[0].at(4.0).q, -10.0);
    }

    #[test]
    fn bent_cantilever_epures_do_not_depend_on_stiffness() {
        let (mut model, mut input) = beam(2.0);
        model.nodes.push(Node {
            id: "C".into(),
            position: Point { x: 2.0, y: 3.0 },
        });
        model.rods.push(Rod::blank("BC".into(), 1, 2));
        input.reconcile(&model);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[2].fx = 7.0;
        input.members[0].ea = 900.0;
        input.members[0].ei = 15.0;
        input.members[1].ea = 1700.0;
        input.members[1].ei = 4.0;
        let numeric = input.solve(&model).unwrap();
        for member in &mut input.members {
            member.ea = 0.0;
            member.ei = 0.0;
        }
        let analytical = input.solve(&model).unwrap();
        near(analytical.actual.reactions[0][0], -7.0);
        near(analytical.actual.reactions[0][2], 21.0);
        for (a, b) in analytical
            .actual
            .members
            .iter()
            .zip(&numeric.actual.members)
        {
            for x in [0.0, a.length / 2.0, a.length] {
                let actual = a.at(x);
                let expected = b.at(x);
                near(actual.n, expected.n);
                near(actual.q, expected.q);
                near(actual.m, expected.m);
            }
        }
    }
    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-7, "{a} != {b}");
    }

    #[test]
    fn cantilever_tip_force_and_unit_diagrams() {
        let (model, mut input) = beam(2.0);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].fy = -5.0;
        let result = input.solve(&model).unwrap();
        near(result.actual.displacements[1][1], -5.0 * 8.0 / (3.0 * 10.0));
        near(result.actual.reactions[0][1], 5.0);
        near(result.actual.reactions[0][2], 10.0);
        near(result.actual.members[0].at(0.0).m, -10.0);
        near(result.actual.members[0].at(2.0).m, 0.0);
        assert_eq!(result.units.len(), 3);
        let uy = result
            .units
            .iter()
            .find(|u| u.component == UnitComponent::Y)
            .unwrap();
        near(uy.result.members[0].at(0.0).m, 2.0);
    }

    #[test]
    fn selected_unit_systems_transfer_independently() {
        let (model, mut input) = beam(2.0);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].fy = -5.0;
        for selected in [
            UnitSelection {
                x: true,
                y: false,
                rotation: false,
            },
            UnitSelection {
                x: false,
                y: true,
                rotation: false,
            },
            UnitSelection {
                x: false,
                y: false,
                rotation: true,
            },
            UnitSelection {
                x: false,
                y: false,
                rotation: false,
            },
        ] {
            input.units = selected;
            let result = input.solve(&model).unwrap();
            let updated = result.apply_to_model(&model, &input).unwrap();
            assert_eq!(
                result.units.len(),
                usize::from(selected.x) + usize::from(selected.y) + usize::from(selected.rotation)
            );
            near(updated.rods[0].load_diagram.left_value(), -10.0);
            assert_eq!(
                updated.rods[0].unit_normal_x_diagram == Diagram::default(),
                !selected.x
            );
            assert_eq!(
                updated.rods[0].unit_y_diagram == Diagram::default(),
                !selected.y
            );
            assert_eq!(
                updated.rods[0].unit_rotation_diagram == Diagram::default(),
                !selected.rotation
            );
            assert_eq!(
                updated
                    .supports
                    .iter()
                    .all(|support| support.unit_x_reaction == 0.0),
                !selected.x
            );
            assert_eq!(
                updated
                    .supports
                    .iter()
                    .all(|support| support.unit_y_reaction == 0.0),
                !selected.y
            );
            assert_eq!(
                updated
                    .supports
                    .iter()
                    .all(|support| support.unit_rotation_reaction == 0.0),
                !selected.rotation
            );
        }
    }

    #[test]
    fn unit_rotation_is_a_positive_counterclockwise_moment() {
        let (model, mut input) = beam(2.0);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].mz = 3.0;
        let result = input.solve(&model).unwrap();
        near(result.actual.displacements[1][2], 3.0 * 2.0 / 10.0);
        near(result.actual.reactions[0][2], -3.0);
        near(result.actual.members[0].at(1.0).m, 3.0);
        let unit = result
            .units
            .iter()
            .find(|u| u.component == UnitComponent::Rotation)
            .unwrap();
        near(unit.result.members[0].at(1.0).m, 1.0);
    }

    #[test]
    fn vertical_member_transforms_global_force_to_local_bending() {
        let (mut model, mut input) = beam(2.0);
        model.nodes[1].position = Point { x: 0.0, y: 2.0 };
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].fx = 5.0;
        let result = input.solve(&model).unwrap();
        near(result.actual.displacements[1][0], 5.0 * 8.0 / (3.0 * 10.0));
        near(result.actual.reactions[0][0], -5.0);
        near(result.actual.reactions[0][2], 10.0);
        near(result.actual.members[0].at(0.0).m, -10.0);
    }

    #[test]
    fn simply_supported_uniform_load() {
        let (model, mut input) = beam(4.0);
        input.nodes[0].support = SupportKind::Pin;
        input.nodes[1].support = SupportKind::Roller;
        input.members[0].qy = -5.0;
        let result = input.solve(&model).unwrap();
        near(result.actual.reactions[0][1], 10.0);
        near(result.actual.reactions[1][1], 10.0);
        near(result.actual.members[0].at(0.0).m, 0.0);
        near(result.actual.members[0].at(2.0).m, 10.0);
        near(result.actual.members[0].at(4.0).m, 0.0);
        near(
            result.actual.displacements[0][2],
            -5.0 * 4.0_f64.powi(3) / (24.0 * 10.0),
        );
    }

    #[test]
    fn local_axes_ignore_stored_endpoint_order_and_can_be_inverted() {
        let (mut model, mut input) = beam(4.0);
        model.local_axis_mode = crate::LocalAxisMode::RightOrUp;
        input.nodes[0].support = SupportKind::Pin;
        input.nodes[1].support = SupportKind::Roller;
        input.members[0].qy = -3.0;
        input.members[0].point_loads.push(PointLoad {
            xi: 0.25,
            fx: 2.0,
            fy: -4.0,
            mz: 1.0,
        });
        let reference = input.solve(&model).unwrap();

        let mut reversed_model = model.clone();
        reversed_model.rods[0].start_node = 1;
        reversed_model.rods[0].end_node = 0;
        let mut reversed_input = input.clone();
        reversed_input.members[0].start_id = "B".into();
        reversed_input.members[0].end_id = "A".into();
        reversed_input.members[0].point_loads[0].xi = 0.75;
        let reversed = reversed_input.solve(&reversed_model).unwrap();
        assert!(reversed_model
            .local_axis_starts_at_end(&reversed_model.rods[0])
            .unwrap());
        for x in [0.5, 2.0, 3.5] {
            let a = reference.actual.members[0].at(x);
            let b = reversed.actual.members[0].at(x);
            near(a.n, b.n);
            near(a.q, b.q);
            near(a.m, b.m);
        }
        for (a, b) in reference
            .actual
            .reactions
            .iter()
            .zip(&reversed.actual.reactions)
        {
            for (a, b) in a.iter().zip(b) {
                near(*a, *b);
            }
        }
        for (a, b) in reference
            .actual
            .reaction_steps(&model, &input, None)
            .iter()
            .zip(
                reversed
                    .actual
                    .reaction_steps(&reversed_model, &reversed_input, None),
            )
        {
            for (a, b) in a.member_end_forces.iter().zip(b.member_end_forces) {
                near(*a, b);
            }
        }

        reversed_model.rods[0].local_axis_inverted = true;
        let inverted = reversed_input.solve(&reversed_model).unwrap();
        assert!(!reversed_model
            .local_axis_starts_at_end(&reversed_model.rods[0])
            .unwrap());
        for x in [0.5, 2.0, 3.5] {
            let a = reference.actual.members[0].at(x);
            let b = inverted.actual.members[0].at(4.0 - x);
            near(a.n, b.n);
            near(a.q, b.q);
            near(a.m, -b.m);
        }
    }

    #[test]
    fn axis_inversion_keeps_transferred_mohr_diagrams_in_stored_geometry() {
        let (model, mut input) = beam(4.0);
        input.nodes[0].support = SupportKind::Pin;
        input.nodes[1].support = SupportKind::Roller;
        input.members[0].qy = -5.0;
        let reference = input
            .solve(&model)
            .unwrap()
            .apply_to_model(&model, &input)
            .unwrap();
        let mut inverted_model = model.clone();
        inverted_model.rods[0].local_axis_inverted = true;
        let inverted = input
            .solve(&inverted_model)
            .unwrap()
            .apply_to_model(&inverted_model, &input)
            .unwrap();
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            near(
                reference.rods[0].load_diagram.value_at(4.0, t),
                inverted.rods[0].load_diagram.value_at(4.0, t),
            );
            near(
                reference.rods[0].shear_diagram.value_at(4.0, t),
                inverted.rods[0].shear_diagram.value_at(4.0, t),
            );
        }
    }

    #[test]
    fn unstable_frame_rejected() {
        let (model, mut input) = beam(2.0);
        input.nodes[0].support = SupportKind::Pin;
        assert!(input.solve(&model).unwrap_err().contains("вырождена"));
    }

    #[test]
    fn midspan_point_force_and_axial_force() {
        let (model, mut input) = beam(4.0);
        input.nodes[0].support = SupportKind::Fixed;
        input.members[0].point_loads.push(PointLoad {
            xi: 0.5,
            fx: 2.0,
            fy: -6.0,
            mz: 0.0,
        });
        let result = input.solve(&model).unwrap();
        near(result.actual.reactions[0][0], -2.0);
        near(result.actual.reactions[0][1], 6.0);
        near(result.actual.members[0].at(0.0).n, 2.0);
        near(result.actual.members[0].at(4.0).n, 0.0);
        near(result.actual.members[0].at(0.0).m, -12.0);
        near(result.actual.members[0].at(4.0).m, 0.0);
    }

    #[test]
    fn member_point_moment_creates_moment_jump() {
        let (model, mut input) = beam(4.0);
        input.nodes[0].support = SupportKind::Fixed;
        input.members[0].point_loads.push(PointLoad {
            xi: 0.5,
            fx: 0.0,
            fy: 0.0,
            mz: 3.0,
        });
        let result = input.solve(&model).unwrap();
        near(result.actual.reactions[0][2], -3.0);
        near(result.actual.members[0].at(1.0).m, 3.0);
        near(result.actual.members[0].at(3.0).m, 0.0);
    }

    #[test]
    fn realistic_stiffness_scale_does_not_look_singular() {
        let (model, mut input) = beam(2.0);
        input.nodes[0].support = SupportKind::Fixed;
        input.members[0].ea = 2.0e11;
        input.members[0].ei = 8.0e6;
        input.nodes[1].fy = -1000.0;
        let result = input.solve(&model).unwrap();
        near(result.actual.reactions[0][1], 1000.0);
        near(
            result.actual.displacements[1][1],
            -1000.0 * 8.0 / (3.0 * 8.0e6),
        );
    }

    #[test]
    fn calculated_epures_transfer_to_mohr_model() {
        let (model, mut input) = beam(4.0);
        input.nodes[0].support = SupportKind::Pin;
        input.nodes[1].support = SupportKind::Roller;
        input.members[0].qy = -5.0;
        let result = input.solve(&model).unwrap();
        let updated = result.apply_to_model(&model, &input).unwrap();
        near(updated.rods[0].load_diagram.midpoint_value(4.0), 10.0);
        near(
            updated.rods[0].unit_y_diagram.midpoint_value(4.0),
            result.units[1].result.members[0].at(2.0).m,
        );
        near(
            updated.rigidity_presets[0].value.numeric_value().unwrap(),
            10.0,
        );
        assert_eq!(model.rods[0].load_diagram, crate::Diagram::default());
    }

    #[test]
    fn transfer_includes_unit_axial_diagram_and_kinematic_reactions() {
        let (mut model, mut input) = beam(2.0);
        input.nodes[0].support = SupportKind::Fixed;
        model.supports.push(SupportMotion {
            node: 0,
            direction: SupportDirection::Horizontal,
            normal_deg: 90.0,
            displacement: 0.03,
            unit_x_reaction: 0.0,
            unit_y_reaction: 0.0,
            unit_rotation_reaction: 0.0,
        });
        let result = input.solve(&model).unwrap();
        let updated = result.apply_to_model(&model, &input).unwrap();
        near(
            updated.rods[0].unit_normal_x_diagram.midpoint_value(2.0),
            1.0,
        );
        let support = updated
            .supports
            .iter()
            .find(|s| s.node == 0 && s.direction == SupportDirection::Horizontal)
            .unwrap();
        near(support.displacement, 0.03);
        near(support.unit_x_reaction, -1.0);
        near(
            crate::calculate_kinematic_displacement_components(&updated)
                .unwrap()
                .horizontal
                .total,
            0.03,
        );
    }

    #[test]
    fn oblique_roller_reaction_is_projected_along_its_normal() {
        let (model, mut input) = beam(2.0);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].support = SupportKind::Roller;
        input.nodes[1].normal_deg = 45.0;
        let result = input.solve(&model).unwrap();
        let updated = result.apply_to_model(&model, &input).unwrap();
        let support = updated.supports.iter().find(|s| s.node == 1).unwrap();
        assert_eq!(support.direction, SupportDirection::Normal);
        near(support.normal_deg, 45.0);
        let expected = (result.units[0].result.reactions[1][0]
            + result.units[0].result.reactions[1][1])
            / 2.0_f64.sqrt();
        near(support.unit_x_reaction, expected);
        let rounded = result
            .apply_to_model_with_rounding(&model, &input, Some(2))
            .unwrap();
        let rounded_support = rounded.supports.iter().find(|s| s.node == 1).unwrap();
        near(rounded_support.unit_x_reaction, expected);
    }

    #[test]
    fn interior_point_load_keeps_transfer_disabled() {
        let (model, mut input) = beam(2.0);
        input.nodes[0].support = SupportKind::Fixed;
        input.members[0].point_loads.push(PointLoad {
            xi: 0.5,
            fx: 0.0,
            fy: -1.0,
            mz: 0.0,
        });
        let result = input.solve(&model).unwrap();
        assert!(result.apply_to_model(&model, &input).is_err());
    }

    #[test]
    fn guided_support_and_horizontal_roller_are_stable() {
        let (model, mut input) = beam(2.0);
        input.nodes[0].support = SupportKind::Guided;
        input.nodes[1].support = SupportKind::Roller;
        input.nodes[1].normal_deg = 0.0;
        input.nodes[0].fx = 5.0;
        let result = input.solve(&model).unwrap();
        assert_eq!(result.constraints, 3);
        near(result.actual.displacements[0][0], 5.0 * 2.0 / 1000.0);
        near(result.actual.reactions[1][0], -5.0);
    }

    #[test]
    fn three_constraints_can_still_leave_a_mechanism() {
        let (model, mut input) = beam(2.0);
        input.nodes[0].support = SupportKind::Pin;
        input.nodes[1].support = SupportKind::Roller;
        input.nodes[1].normal_deg = 0.0;
        assert!(input.solve(&model).unwrap_err().contains("вырождена"));
    }

    #[test]
    fn internal_end_hinge_releases_both_sides_of_moment() {
        let (mut model, mut input) = beam(2.0);
        model.nodes.push(Node {
            id: "B".into(),
            position: Point { x: 4.0, y: 0.0 },
        });
        model.nodes[1].id = "H".into();
        model.rods[0].release_end_moment = true;
        model.rods.push(Rod::blank("HB".into(), 1, 2));
        model.target_node = 2;
        input.reconcile(&model);
        input.target_node_id = "B".into();
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[2].support = SupportKind::Roller;
        input.members[1].qy = -5.0;
        let numeric = input.solve(&model).unwrap();
        near(numeric.actual.members[0].at(2.0).m, 0.0);
        near(numeric.actual.members[1].at(0.0).m, 0.0);
        near(numeric.actual.members[1].at(2.0).m, 0.0);
        near(numeric.actual.members[1].at(1.0).m, 2.5);
        near(numeric.actual.reactions[0][1], 5.0);
        near(numeric.actual.reactions[2][1], 5.0);
        for step in numeric.actual.reaction_steps(&model, &input, None) {
            for i in 0..3 {
                near(
                    step.member_end_forces[i] - step.applied_load[i],
                    step.reaction[i],
                );
            }
        }
        for member in &mut input.members {
            member.ea = 0.0;
            member.ei = 0.0;
        }
        let symbolic = input.solve(&model).unwrap();
        assert_eq!(symbolic.stiffness_mode, StiffnessMode::Determinate);
        near(symbolic.actual.members[1].at(1.0).m, 2.5);
        input.target_node_id = "H".into();
        input.units.rotation = false;
        let hinge_translation = input.solve(&model).unwrap();
        let transferred = hinge_translation.apply_to_model(&model, &input).unwrap();
        assert_eq!(transferred.target_node, 1);
        assert_eq!(
            transferred.rods[0].unit_rotation_diagram,
            Diagram::default()
        );
    }

    #[test]
    fn hinge_rejects_mechanism_and_unconnected_joint_moment() {
        let (mut model, mut input) = beam(2.0);
        model.nodes.push(Node {
            id: "C".into(),
            position: Point { x: 4.0, y: 0.0 },
        });
        model.rods[0].release_end_moment = true;
        model.rods.push(Rod::blank("BC".into(), 1, 2));
        model.target_node = 2;
        input.reconcile(&model);
        input.target_node_id = "C".into();
        input.nodes[0].support = SupportKind::Pin;
        input.nodes[2].support = SupportKind::Roller;
        assert!(input.solve(&model).is_err());
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].mz = 1.0;
        let mixed = input.solve(&model).unwrap();
        near(mixed.actual.members[0].at(2.0).m, 0.0);
        near(mixed.actual.members[1].end_forces[2], 1.0);
        model.rods[1].release_start_moment = true;
        assert!(model.validate_hinges().is_ok());
        assert!(input.solve(&model).unwrap_err().contains("узловой момент"));
        input.nodes[1].mz = 0.0;
        input.units.rotation = false;
        for member in &mut input.members {
            member.ea = 0.0;
            member.ei = 0.0;
        }
        let both_released = input.solve(&model).unwrap();
        assert_eq!(both_released.stiffness_mode, StiffnessMode::Determinate);
        assert_eq!(both_released.constraints, 4);
    }

    #[test]
    fn three_rod_pin_joint_has_zero_end_moments_and_no_fictitious_reaction() {
        let nodes = [
            ("A", 0.0, 0.0),
            ("H", 2.0, 0.0),
            ("C", 4.0, 0.0),
            ("D", 2.0, 2.0),
        ]
        .into_iter()
        .map(|(id, x, y)| Node {
            id: id.into(),
            position: Point { x, y },
        })
        .collect();
        let mut rods = vec![
            Rod::blank("AH".into(), 0, 1),
            Rod::blank("HC".into(), 1, 2),
            Rod::blank("HD".into(), 1, 3),
        ];
        rods[0].release_end_moment = true;
        rods[1].release_start_moment = true;
        rods[2].release_start_moment = true;
        let mut model = StructuralModel {
            nodes,
            rods,
            target_node: 1,
            ..Default::default()
        };
        assert!(model.validate().is_ok());
        assert!(!model.has_rotational_connection(1));
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.target_node_id = "H".into();
        input.units.rotation = false;
        for &node in &[0, 2, 3] {
            input.nodes[node].support = SupportKind::Fixed;
        }
        input.nodes[1].fy = -12.0;
        for member in &mut input.members {
            member.ea = 1000.0;
            member.ei = 10.0;
        }
        let result = input.solve(&model).unwrap();
        assert_eq!(result.constraints, 9);
        for (index, end) in [(0, 5), (1, 2), (2, 2)] {
            near(result.actual.members[index].end_forces[end], 0.0);
        }
        near(result.actual.reactions[1][2], 0.0);
        near(result.actual.displacements[1][2], 0.0);
        near(
            result.actual.reactions.iter().map(|r| r[1]).sum::<f64>(),
            12.0,
        );
        input.nodes[1].mz = 1.0;
        assert!(input.solve(&model).unwrap_err().contains("узловой момент"));
        input.nodes[1].mz = 0.0;
        input.units.rotation = true;
        assert!(input.solve(&model).unwrap_err().contains("общего поворота"));
        input.units.rotation = false;
        input.nodes[1].support = SupportKind::Fixed;
        assert!(input
            .solve(&model)
            .unwrap_err()
            .contains("закрепление поворота"));
        input.nodes[1].support = SupportKind::Free;
        model.supports.push(SupportMotion {
            node: 1,
            direction: SupportDirection::Rotation,
            normal_deg: 90.0,
            displacement: 0.0,
            unit_x_reaction: 0.0,
            unit_y_reaction: 0.0,
            unit_rotation_reaction: 0.0,
        });
        assert!(model
            .validate_hinges()
            .unwrap_err()
            .contains("опору по повороту"));
    }

    #[test]
    fn mixed_three_rod_joint_transmits_moment_only_through_rigid_ends() {
        let nodes = [
            ("A", 0.0, 0.0),
            ("H", 2.0, 0.0),
            ("C", 4.0, 0.0),
            ("D", 2.0, 2.0),
        ]
        .into_iter()
        .map(|(id, x, y)| Node {
            id: id.into(),
            position: Point { x, y },
        })
        .collect();
        let mut rods = vec![
            Rod::blank("AH".into(), 0, 1),
            Rod::blank("HC".into(), 1, 2),
            Rod::blank("HD".into(), 1, 3),
        ];
        rods[2].release_start_moment = true;
        let model = StructuralModel {
            nodes,
            rods,
            target_node: 1,
            ..Default::default()
        };
        assert!(model.has_rotational_connection(1));
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.target_node_id = "H".into();
        for &node in &[0, 2, 3] {
            input.nodes[node].support = SupportKind::Fixed;
        }
        input.nodes[1].mz = 10.0;
        input.units.rotation = true;
        for member in &mut input.members {
            member.ea = 1000.0;
            member.ei = 10.0;
        }
        let result = input.solve(&model).unwrap();
        near(result.actual.members[2].end_forces[2], 0.0);
        near(
            result.actual.members[0].end_forces[5] + result.actual.members[1].end_forces[2],
            10.0,
        );
        near(result.actual.reactions[1][2], 0.0);
        assert!(result
            .units
            .iter()
            .any(|u| u.component == UnitComponent::Rotation));
    }
}

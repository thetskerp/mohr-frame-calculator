//! Поэтажный расчёт статически определимой горизонтальной балки.
//! Шарнирные силы — внутренние неизвестные, условные опоры не добавляются в модель.

use crate::fem::{FemProject, SupportKind};
use crate::StructuralModel;

const TOL: f64 = 1e-8;

#[derive(Debug, Clone)]
pub struct FloorSegment {
    pub first_node: usize,
    pub last_node: usize,
    pub first_rod: usize,
    pub last_rod: usize,
    /// Число независимых плоских связей с основанием (0..3).
    pub ground_rank: usize,
    /// Число независимых вертикальных связей для расчёта балки (0..2).
    pub bending_rank: usize,
    /// Очередь расчёта: 0 — верхний этаж, далее передача шарнирных сил вниз.
    pub stage: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct FloorSection {
    pub m: f64,
    pub q: f64,
}

#[derive(Debug, Clone)]
pub struct FloorScheme {
    /// Узлы и стержни упорядочены слева направо, независимо от порядка их ввода.
    pub nodes: Vec<usize>,
    pub rods: Vec<usize>,
    pub hinges: Vec<usize>,
    pub segments: Vec<FloorSegment>,
    pub reactions: Vec<[f64; 3]>,
    /// Сила в шарнире на левый участок: [Fx, Fy]. На правый действует противоположная.
    pub hinge_forces: Vec<[f64; 2]>,
    pub member_sections: Vec<Vec<(f64, FloorSection)>>,
    member_functions: Vec<Option<MemberFunction>>,
}

#[derive(Debug, Clone)]
struct MemberFunction {
    length: f64,
    m0: f64,
    q0: f64,
    qy: f64,
    point_loads: Vec<(f64, f64, f64)>, // x, Fy, Mz
}

#[derive(Clone, Copy)]
struct ReactionColumn {
    node: usize,
    direction: [f64; 3],
    segment: usize,
}

fn rank(mut rows: Vec<Vec<f64>>) -> usize {
    if rows.is_empty() || rows[0].is_empty() {
        return 0;
    }
    let columns = rows[0].len();
    let mut pivot_row = 0;
    for column in 0..columns {
        let Some((best, magnitude)) = (pivot_row..rows.len())
            .map(|r| (r, rows[r][column].abs()))
            .max_by(|a, b| a.1.total_cmp(&b.1))
        else {
            break;
        };
        if magnitude < TOL {
            continue;
        }
        rows.swap(pivot_row, best);
        let divisor = rows[pivot_row][column];
        for value in &mut rows[pivot_row][column..] {
            *value /= divisor;
        }
        let pivot_values = rows[pivot_row][column..].to_vec();
        for (r, row) in rows.iter_mut().enumerate() {
            if r == pivot_row {
                continue;
            }
            let factor = row[column];
            for (value, pivot) in row[column..].iter_mut().zip(&pivot_values) {
                *value -= factor * pivot;
            }
        }
        pivot_row += 1;
        if pivot_row == rows.len() {
            break;
        }
    }
    pivot_row
}

fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Result<Vec<f64>, String> {
    let n = b.len();
    for column in 0..n {
        let best = (column..n)
            .max_by(|&i, &j| a[i][column].abs().total_cmp(&a[j][column].abs()))
            .ok_or("пустая система равновесия")?;
        if a[best][column].abs() < TOL {
            return Err("схема геометрически изменяема: опорные и шарнирные связи зависимы".into());
        }
        a.swap(column, best);
        b.swap(column, best);
        let pivot = a[column][column];
        let pivot_values = a[column][column..].to_vec();
        for row in column + 1..n {
            let factor = a[row][column] / pivot;
            for (value, coefficient) in a[row][column..].iter_mut().zip(&pivot_values) {
                *value -= factor * coefficient;
            }
            b[row] -= factor * b[column];
        }
    }
    let mut x = vec![0.0; n];
    for row in (0..n).rev() {
        x[row] = (b[row] - (row + 1..n).map(|col| a[row][col] * x[col]).sum::<f64>()) / a[row][row];
    }
    Ok(x)
}

fn add_column(a: &mut [Vec<f64>], segment: usize, column: usize, x: f64, vector: [f64; 3]) {
    let base = segment * 3;
    a[base][column] += vector[0];
    a[base + 1][column] += vector[1];
    a[base + 2][column] += x * vector[1] + vector[2];
}

impl FloorScheme {
    pub fn calculate(model: &StructuralModel, fem: &FemProject) -> Result<Self, String> {
        model.validate_hinges()?;
        if !fem.is_aligned(model) {
            return Err("Обновите геометрию модели МКЭ перед поэтажным расчётом".into());
        }
        if model.rods.is_empty() {
            return Err("Для поэтажного расчёта задайте балку".into());
        }
        if model.rods.iter().any(|rod| rod.is_tie) {
            return Err("Поэтажный расчёт предназначен для балки без затяжки; раму с затяжкой рассчитывайте отдельно".into());
        }
        if model
            .nodes
            .iter()
            .any(|node| !node.position.x.is_finite() || !node.position.y.is_finite())
        {
            return Err("Координаты балки должны быть конечными числами".into());
        }
        let y = model.nodes[model.rods[0].start_node].position.y;
        if model
            .nodes
            .iter()
            .any(|node| (node.position.y - y).abs() > TOL)
        {
            return Err("Поэтажный расчёт пока поддерживает только горизонтальные балки".into());
        }
        let mut nodes: Vec<usize> = (0..model.nodes.len()).collect();
        nodes.sort_by(|&a, &b| {
            model.nodes[a]
                .position
                .x
                .total_cmp(&model.nodes[b].position.x)
        });
        if nodes.len() != model.rods.len() + 1 {
            return Err("Балка должна быть одной неразветвлённой цепью стержней".into());
        }
        let mut rods = Vec::new();
        for pair in nodes.windows(2) {
            let x0 = model.nodes[pair[0]].position.x;
            let x1 = model.nodes[pair[1]].position.x;
            if x1 - x0 <= TOL {
                return Err("Узлы балки должны иметь разные координаты X".into());
            }
            let matches: Vec<_> = model
                .rods
                .iter()
                .enumerate()
                .filter(|(_, rod)| {
                    (rod.start_node == pair[0] && rod.end_node == pair[1])
                        || (rod.start_node == pair[1] && rod.end_node == pair[0])
                })
                .map(|(index, _)| index)
                .collect();
            if matches.len() != 1 {
                return Err("Стержни балки должны соединять соседние узлы без пропусков".into());
            }
            rods.push(matches[0]);
        }
        let hinges: Vec<_> = nodes[1..nodes.len() - 1]
            .iter()
            .copied()
            .filter(|&node| model.is_internal_hinge_node(node))
            .collect();
        if hinges.is_empty() {
            return Err("Поэтажная схема нужна для балки с внутренним шарниром".into());
        }
        let mut cuts = vec![0];
        cuts.extend(
            hinges
                .iter()
                .map(|hinge| nodes.iter().position(|node| node == hinge).unwrap_or(0)),
        );
        cuts.push(nodes.len() - 1);
        let mut segments: Vec<FloorSegment> = cuts
            .windows(2)
            .map(|pair| FloorSegment {
                first_node: nodes[pair[0]],
                last_node: nodes[pair[1]],
                first_rod: pair[0],
                last_rod: pair[1] - 1,
                ground_rank: 0,
                bending_rank: 0,
                stage: 0,
            })
            .collect();
        let mut node_segment = vec![usize::MAX; model.nodes.len()];
        for (index, pair) in cuts.windows(2).enumerate() {
            for &node in &nodes[pair[0]..=pair[1]] {
                if !model.is_internal_hinge_node(node) {
                    node_segment[node] = index;
                }
            }
        }
        let mut columns = Vec::<ReactionColumn>::new();
        for (node, support) in fem.nodes.iter().enumerate() {
            if !support.normal_deg.is_finite()
                || !support.fx.is_finite()
                || !support.fy.is_finite()
                || !support.mz.is_finite()
            {
                return Err(format!(
                    "Точка {}: некорректная опора или нагрузка",
                    support.id
                ));
            }
            if model.is_internal_hinge_node(node) {
                if support.support != SupportKind::Free
                    || support.fx.abs() > TOL
                    || support.fy.abs() > TOL
                    || support.mz.abs() > TOL
                {
                    return Err(format!(
                        "Точка {}: нагрузка или опора на внутреннем шарнире пока не поддерживается",
                        support.id
                    ));
                }
                continue;
            }
            let segment = node_segment[node];
            let normal = support.normal_deg.to_radians();
            let normal = [normal.cos(), normal.sin(), 0.0];
            let directions: Vec<[f64; 3]> = match support.support {
                SupportKind::Free => vec![],
                SupportKind::Fixed => vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                SupportKind::Pin => vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                SupportKind::Roller => vec![normal],
                SupportKind::Guided => vec![normal, [0.0, 0.0, 1.0]],
            };
            columns.extend(directions.into_iter().map(|direction| ReactionColumn {
                node,
                direction,
                segment,
            }));
        }
        for (index, segment) in segments.iter_mut().enumerate() {
            let local: Vec<_> = columns.iter().filter(|c| c.segment == index).collect();
            let wrench: Vec<Vec<f64>> = (0..3)
                .map(|row| {
                    local
                        .iter()
                        .map(|col| {
                            let x = model.nodes[col.node].position.x;
                            match row {
                                0 => col.direction[0],
                                1 => col.direction[1],
                                _ => x * col.direction[1] + col.direction[2],
                            }
                        })
                        .collect()
                })
                .collect();
            segment.ground_rank = rank(wrench);
            let bending = vec![
                local.iter().map(|c| c.direction[1]).collect(),
                local
                    .iter()
                    .map(|c| model.nodes[c.node].position.x * c.direction[1] + c.direction[2])
                    .collect(),
            ];
            segment.bending_rank = rank(bending);
        }
        let unknowns = columns.len() + 2 * hinges.len();
        let equations = 3 * segments.len();
        if unknowns < equations {
            return Err(format!(
                "У балки недостаточно связей: неизвестных {unknowns}, уравнений равновесия {equations}. Возможен механизм"
            ));
        }
        if unknowns > equations {
            return Err(format!(
                "У балки лишние связи: неизвестных {unknowns}, уравнений равновесия {equations}. Поэтажный статически определимый расчёт неприменим"
            ));
        }
        let mut a = vec![vec![0.0; unknowns]; equations];
        let mut b = vec![0.0; equations];
        for (index, col) in columns.iter().enumerate() {
            add_column(
                &mut a,
                col.segment,
                index,
                model.nodes[col.node].position.x,
                col.direction,
            );
        }
        for (hinge_index, &node) in hinges.iter().enumerate() {
            let x = model.nodes[node].position.x;
            for (offset, direction) in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into_iter().enumerate() {
                let column = columns.len() + 2 * hinge_index + offset;
                add_column(&mut a, hinge_index, column, x, direction);
                add_column(
                    &mut a,
                    hinge_index + 1,
                    column,
                    x,
                    [-direction[0], -direction[1], 0.0],
                );
            }
        }
        for (node, load) in fem.nodes.iter().enumerate() {
            if model.is_internal_hinge_node(node) {
                continue;
            }
            if load.fx.abs() > TOL {
                return Err(
                    "Поэтажный расчёт пока допускает только вертикальные нагрузки и моменты".into(),
                );
            }
            let base = 3 * node_segment[node];
            b[base + 1] -= load.fy;
            b[base + 2] -= model.nodes[node].position.x * load.fy + load.mz;
        }
        for (order, &rod_index) in rods.iter().enumerate() {
            let member = &fem.members[rod_index];
            if !member.qx.is_finite() || !member.qy.is_finite() {
                return Err(format!(
                    "Стержень {}: некорректная распределённая нагрузка",
                    member.id
                ));
            }
            if member.qx.abs() > TOL || member.point_loads.iter().any(|load| load.fx.abs() > TOL) {
                return Err(
                    "Поэтажный расчёт пока допускает только вертикальные нагрузки и моменты".into(),
                );
            }
            let x0 = model.nodes[nodes[order]].position.x;
            let x1 = model.nodes[nodes[order + 1]].position.x;
            let length = x1 - x0;
            let base = 3 * cuts
                .windows(2)
                .position(|pair| order >= pair[0] && order < pair[1])
                .unwrap_or(0);
            b[base + 1] -= member.qy * length;
            b[base + 2] -= member.qy * length * (x0 + x1) / 2.0;
            for load in &member.point_loads {
                if !(0.0..=1.0).contains(&load.xi)
                    || !load.xi.is_finite()
                    || !load.fx.is_finite()
                    || !load.fy.is_finite()
                    || !load.mz.is_finite()
                {
                    return Err(format!(
                        "Стержень {}: некорректная сосредоточенная нагрузка",
                        member.id
                    ));
                }
                if load.xi <= TOL || load.xi >= 1.0 - TOL {
                    return Err(format!(
                        "Стержень {}: нагрузку на конце задайте в узле; нагружение шарнира пока не поддерживается",
                        member.id
                    ));
                }
                let from = model.rods[rod_index].start_node == nodes[order];
                let x = x0 + length * if from { load.xi } else { 1.0 - load.xi };
                b[base + 1] -= load.fy;
                b[base + 2] -= x * load.fy + load.mz;
            }
        }
        // Полная система проверяет независимость *всех* связей, включая
        // горизонтальную. Изолированные балки затем решаются сверху вниз
        // по двум уравнениям изгиба с передачей найденных шарнирных сил.
        let mut values = solve(a.clone(), b.clone())?;
        // Участок можно решить как отдельную балку, когда осталось ровно две
        // независимые изгибные неизвестные (вертикальные силы/момент).
        // После решения силы на его граничных шарнирах известны соседям.
        let mut done = vec![false; segments.len()];
        let mut known_hinges = vec![false; hinges.len()];
        let mut staged = vec![None; unknowns];
        let mut stage = 0;
        while done.iter().any(|value| !value) {
            let mut ready = Vec::new();
            for (index, finished) in done.iter().enumerate() {
                if *finished {
                    continue;
                }
                let mut candidates: Vec<usize> = columns
                    .iter()
                    .enumerate()
                    .filter(|(_, col)| col.segment == index)
                    .filter(|(_, col)| col.direction[1].abs() > TOL || col.direction[2].abs() > TOL)
                    .map(|(column, _)| column)
                    .collect();
                for (hinge_index, _) in hinges.iter().enumerate() {
                    if !known_hinges[hinge_index]
                        && (hinge_index == index || hinge_index + 1 == index)
                    {
                        candidates.push(columns.len() + 2 * hinge_index + 1);
                    }
                }
                if candidates.len() == 2
                    && rank(vec![
                        candidates
                            .iter()
                            .map(|&col| a[3 * index + 1][col])
                            .collect(),
                        candidates
                            .iter()
                            .map(|&col| a[3 * index + 2][col])
                            .collect(),
                    ]) == 2
                {
                    ready.push((index, candidates));
                }
            }
            if ready.is_empty() {
                return Err("Связи независимы, но не удалось получить последовательность поэтажного расчёта. Проверьте направления опор и шарниры".into());
            }
            let previous = staged.clone();
            for (index, candidates) in &ready {
                let base = 3 * index;
                let mut rhs = [b[base + 1], b[base + 2]];
                for (column, value) in previous.iter().enumerate() {
                    if let Some(value) = value {
                        rhs[0] -= a[base + 1][column] * value;
                        rhs[1] -= a[base + 2][column] * value;
                    }
                }
                let first = candidates[0];
                let second = candidates[1];
                let (ay, am) = (a[base + 1][first], a[base + 2][first]);
                let (by, bm) = (a[base + 1][second], a[base + 2][second]);
                let determinant = ay * bm - by * am;
                for (column, value) in [
                    (first, (rhs[0] * bm - by * rhs[1]) / determinant),
                    (second, (ay * rhs[1] - rhs[0] * am) / determinant),
                ] {
                    if staged[column].is_some_and(|old| (old - value).abs() > 1e-7) {
                        return Err("Соседние участки дали несовместимые силы в шарнире".into());
                    }
                    staged[column] = Some(value);
                }
                done[*index] = true;
                segments[*index].stage = stage;
            }
            for (index, _) in ready {
                if index > 0 {
                    known_hinges[index - 1] = true;
                }
                if index < hinges.len() {
                    known_hinges[index] = true;
                }
            }
            stage += 1;
        }
        for (column, value) in staged.into_iter().enumerate() {
            if let Some(value) = value {
                if (values[column] - value).abs() > 1e-7 * values[column].abs().max(1.0) {
                    return Err("Поэтажные уравнения не совпали с общим равновесием балки".into());
                }
                values[column] = value;
            }
        }
        let mut reactions = vec![[0.0; 3]; model.nodes.len()];
        for (index, col) in columns.iter().enumerate() {
            for (component, value) in reactions[col.node].iter_mut().enumerate() {
                *value += values[index] * col.direction[component];
            }
        }
        let hinge_forces: Vec<[f64; 2]> = (0..hinges.len())
            .map(|index| {
                [
                    values[columns.len() + 2 * index],
                    values[columns.len() + 2 * index + 1],
                ]
            })
            .collect();
        let mut member_sections = vec![Vec::new(); model.rods.len()];
        let mut member_functions = vec![None; model.rods.len()];
        for (order, &rod_index) in rods.iter().enumerate() {
            let x0 = model.nodes[nodes[order]].position.x;
            let x1 = model.nodes[nodes[order + 1]].position.x;
            let length = x1 - x0;
            let mut breakpoints = vec![0.0, 0.5, 1.0];
            for load in &fem.members[rod_index].point_loads {
                let from = model.rods[rod_index].start_node == nodes[order];
                let t = if from { load.xi } else { 1.0 - load.xi };
                if t > TOL && t < 1.0 - TOL {
                    breakpoints.extend([t - 1e-9, t, t + 1e-9]);
                }
            }
            for sample in 0..=80 {
                breakpoints.push(sample as f64 / 80.0);
            }
            breakpoints.sort_by(f64::total_cmp);
            breakpoints.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
            for t in breakpoints {
                let x = x0 + t * length;
                let mut q = 0.0;
                let mut m = 0.0;
                for &left_node in &nodes[..=order] {
                    let position = model.nodes[left_node].position.x;
                    q += fem.nodes[left_node].fy + reactions[left_node][1];
                    m += (fem.nodes[left_node].fy + reactions[left_node][1]) * (x - position)
                        - fem.nodes[left_node].mz
                        - reactions[left_node][2];
                }
                for (earlier, &left_rod) in rods.iter().enumerate().take(order + 1) {
                    let begin = model.nodes[nodes[earlier]].position.x;
                    let end = x.min(model.nodes[nodes[earlier + 1]].position.x);
                    let covered = (end - begin).max(0.0);
                    let member = &fem.members[left_rod];
                    q += member.qy * covered;
                    m += member.qy * covered * (x - begin - covered / 2.0);
                    for load in &member.point_loads {
                        let forward = model.rods[left_rod].start_node == nodes[earlier];
                        let at = begin
                            + (model.nodes[nodes[earlier + 1]].position.x - begin)
                                * if forward { load.xi } else { 1.0 - load.xi };
                        if at <= x + 1e-12 {
                            q += load.fy;
                            m += load.fy * (x - at) - load.mz;
                        }
                    }
                }
                member_sections[rod_index].push((t, FloorSection { m, q }));
            }
            let start = member_sections[rod_index][0].1;
            let forward = model.rods[rod_index].start_node == nodes[order];
            member_functions[rod_index] = Some(MemberFunction {
                length,
                m0: start.m,
                q0: start.q,
                qy: fem.members[rod_index].qy,
                point_loads: fem.members[rod_index]
                    .point_loads
                    .iter()
                    .map(|load| {
                        (
                            length * if forward { load.xi } else { 1.0 - load.xi },
                            load.fy,
                            load.mz,
                        )
                    })
                    .collect(),
            });
        }
        Ok(Self {
            nodes,
            rods,
            hinges,
            segments,
            reactions,
            hinge_forces,
            member_sections,
            member_functions,
        })
    }

    pub fn section(&self, rod: usize, t: f64) -> Option<FloorSection> {
        let function = self.member_functions.get(rod)?.as_ref()?;
        let x = t.clamp(0.0, 1.0) * function.length;
        let mut m = function.m0 + function.q0 * x + function.qy * x * x / 2.0;
        let mut q = function.q0 + function.qy * x;
        for &(at, fy, mz) in &function.point_loads {
            if x + 1e-10 >= at {
                q += fy;
                m += fy * (x - at) - mz;
            }
        }
        Some(FloorSection { m, q })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fem::PointLoad;
    use crate::{Node, Point, Rod};

    fn example(extra_vertical: bool) -> (StructuralModel, FemProject) {
        let xs: Vec<f64> = if extra_vertical {
            vec![0.0, 2.0, 4.0, 6.0, 8.0, 9.0, 10.0]
        } else {
            vec![0.0, 2.0, 4.0, 6.0, 8.0, 10.0]
        };
        let mut model = StructuralModel {
            nodes: xs
                .iter()
                .enumerate()
                .map(|(index, &x)| Node {
                    id: format!("P{index}"),
                    position: Point { x, y: 0.0 },
                })
                .collect(),
            rods: (0..xs.len() - 1)
                .map(|index| Rod::blank(format!("R{index}"), index, index + 1))
                .collect(),
            target_node: 1,
            ..Default::default()
        };
        model.rods[1].release_end_moment = true;
        model.rods[2].release_end_moment = true;
        let mut fem = FemProject::default();
        fem.reconcile(&model);
        fem.target_node_id = model.nodes[1].id.clone();
        fem.nodes[0].support = SupportKind::Roller;
        fem.nodes[1].support = SupportKind::Roller;
        fem.nodes[4].support = SupportKind::Roller;
        if extra_vertical {
            fem.nodes[5].support = SupportKind::Roller;
            fem.nodes[6].support = SupportKind::Roller;
        } else {
            fem.nodes[5].support = SupportKind::Pin;
        }
        fem.members[2].point_loads.push(PointLoad {
            xi: 0.5,
            fy: -10.0,
            ..PointLoad::default()
        });
        for member in &mut fem.members[3..] {
            member.qy = -2.0;
        }
        (model, fem)
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-7, "{a} != {b}");
    }

    #[test]
    fn suspended_span_transfers_load_to_both_supporting_parts() {
        let (model, fem) = example(false);
        let result = FloorScheme::calculate(&model, &fem).unwrap();
        assert_eq!(result.segments.len(), 3);
        assert_eq!(
            result
                .segments
                .iter()
                .map(|s| s.bending_rank)
                .collect::<Vec<_>>(),
            vec![2, 0, 2]
        );
        assert_eq!(
            result.segments.iter().map(|s| s.stage).collect::<Vec<_>>(),
            vec![1, 0, 1]
        );
        near(result.hinge_forces[0][1], -5.0);
        near(result.hinge_forces[1][1], 5.0);
        near(result.reactions[0][1], -5.0);
        near(result.reactions[1][1], 10.0);
        near(result.reactions[4][1], 18.0);
        near(result.reactions[5][1], -5.0);
        near(result.section(2, 0.0).unwrap().m, 0.0);
        near(result.section(2, 1.0).unwrap().m, 0.0);
        near(result.section(2, 0.5).unwrap().m, 5.0);
        let fem_result = fem.solve(&model).unwrap();
        for (calculated, reference) in result.reactions.iter().zip(&fem_result.actual.reactions) {
            near(calculated[0], reference[0]);
            near(calculated[1], reference[1]);
            near(calculated[2], reference[2]);
        }
    }

    #[test]
    fn three_parallel_vertical_supports_leave_horizontal_mechanism() {
        let (model, fem) = example(true);
        let error = FloorScheme::calculate(&model, &fem).unwrap_err();
        assert!(error.contains("геометрически изменяема"), "{error}");
    }

    #[test]
    fn rejects_horizontal_load_for_current_scope() {
        let (model, mut fem) = example(false);
        fem.nodes[1].fx = 1.0;
        assert!(FloorScheme::calculate(&model, &fem)
            .unwrap_err()
            .contains("только вертикальные"));
    }

    #[test]
    fn moment_and_distributed_load_epures_match_fem() {
        let (model, mut fem) = example(false);
        fem.nodes[1].mz = 8.0;
        let floor = FloorScheme::calculate(&model, &fem).unwrap();
        let reference = fem.solve(&model).unwrap();
        for (index, member) in reference.actual.members.iter().enumerate() {
            for t in [0.25, 0.37, 0.5, 0.75] {
                let expected = member.at(member.length * t);
                let actual = floor.section(index, t).unwrap();
                near(actual.m, expected.m);
                near(actual.q, expected.q);
            }
        }
    }

    #[test]
    fn stored_member_direction_does_not_change_floor_result() {
        let (mut model, mut fem) = example(false);
        fem.members[2].point_loads[0].xi = 0.25;
        let original = FloorScheme::calculate(&model, &fem).unwrap();
        let rod = &mut model.rods[2];
        std::mem::swap(&mut rod.start_node, &mut rod.end_node);
        std::mem::swap(&mut rod.release_start_moment, &mut rod.release_end_moment);
        let member = &mut fem.members[2];
        std::mem::swap(&mut member.start_id, &mut member.end_id);
        fem.members[2].point_loads[0].xi = 0.75;
        let reversed = FloorScheme::calculate(&model, &fem).unwrap();
        for (a, b) in original.reactions.iter().zip(&reversed.reactions) {
            for component in 0..3 {
                near(a[component], b[component]);
            }
        }
        for t in [0.2, 0.4, 0.8] {
            near(
                original.section(2, t).unwrap().m,
                reversed.section(2, t).unwrap().m,
            );
            near(
                original.section(2, t).unwrap().q,
                reversed.section(2, t).unwrap().q,
            );
        }
    }
}

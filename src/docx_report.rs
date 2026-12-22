//! Формирование переносимого отчёта Microsoft Word без внешнего рантайма.
//!
//! DOCX является ZIP-контейнером с XML Open Packaging Convention. Здесь
//! используется несжатый ZIP: файл немного больше, зато одинаково создаётся
//! на macOS и Windows и не требует установленного Word или Python.

use std::io::Cursor;

use crate::{
    calculate_displacement_components_with_rounding,
    calculate_kinematic_displacement_components_with_rounding,
    calculate_thermal_displacement_components_with_rounding,
    fem::{
        FemProject, FemResult, LoadCaseResult, SectionForces, StiffnessMode, SupportKind,
        UnitComponent,
    },
    force_method::{
        effective_ea, effective_ei, FlexibilityTerm, ForceMethodResult, ReleasedAction,
    },
    format_number,
    piecewise::{ForcePolynomial, ForceQuantity, PiecewiseMemberForces},
    CalculationResult, Diagram, DisplacementComponents, EffectsSelection, FiberSide,
    IntegrationMethod, KinematicDisplacementComponents, KinematicResult, Rigidity, StructuralModel,
    SupportDirection, ThermalCalculationResult, ThermalDisplacementComponents, ThermalExpansion,
};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

const REPORT_IMAGE_WIDTH: u32 = 1000;
const REPORT_IMAGE_HEIGHT: u32 = 650;

/// PNG эпюры, снятый непосредственно с Qt FrameView. Если снимок не передан,
/// автономный генератор отчёта использует встроенную отрисовку.
pub struct ForceReportDiagram {
    pub stage: u8,
    pub unit_case: usize,
    pub field: u8,
    pub png: Vec<u8>,
}

/// Независимый состав отчёта МКЭ; выбор сохраняется в открытом окне калькулятора.
#[derive(Debug, Clone, Copy)]
pub struct FemReportSections {
    pub geometry: bool,
    pub loads: bool,
    pub stability: bool,
    pub reactions: bool,
    pub actual_diagrams: bool,
    pub unit_diagrams: bool,
}

impl Default for FemReportSections {
    fn default() -> Self {
        Self {
            geometry: true,
            loads: true,
            stability: true,
            reactions: true,
            actual_diagrams: true,
            unit_diagrams: true,
        }
    }
}

impl FemReportSections {
    fn any(self) -> bool {
        self.geometry
            || self.loads
            || self.stability
            || self.reactions
            || self.actual_diagrams
            || self.unit_diagrams
    }
}

/// Отдельный отчёт МКЭ с независимым выбором разделов.
pub fn build_fem_word_report(
    model: &StructuralModel,
    input: &FemProject,
    result: &FemResult,
    sections: FemReportSections,
) -> Result<Vec<u8>, String> {
    model.validate()?;
    if !input.is_aligned(model) {
        return Err("геометрия МКЭ не совпадает с текущей рамой".into());
    }
    if !sections.any() {
        return Err("отметьте хотя бы один раздел отчёта МКЭ".into());
    }
    let mut body = String::new();
    let mut images: Vec<(String, Vec<u8>)> = Vec::new();
    body.push_str(&paragraph(
        "Расчёт плоской стержневой рамы методом конечных элементов",
        Some("Title"),
        true,
    ));
    body.push_str(&paragraph(
        &format!("Целевая точка: {}. Плоский элемент Эйлера — Бернулли; три степени свободы в узле (uₓ, uᵧ, φ).", input.target_node_id),
        None, false,
    ));
    body.push_str(&paragraph(
        "Реакции в таблицах приведены как знаковые проекции на глобальные оси X, Y и Mz. Настройка стрелок меняет только схематическое представление.",
        None, false,
    ));

    if sections.geometry {
        body.push_str(&heading("Геометрия рамы", 1));
        let rows = model
            .nodes
            .iter()
            .map(|n| {
                vec![
                    n.id.clone(),
                    format_number(n.position.x),
                    format_number(n.position.y),
                ]
            })
            .collect::<Vec<_>>();
        body.push_str(&table(&["Точка", "X", "Y"], &rows));
        let rows = model
            .rods
            .iter()
            .map(|r| {
                let reversed = model.local_axis_starts_at_end(r).unwrap_or(false);
                let (axis_start, axis_end) = if reversed {
                    (r.end_node, r.start_node)
                } else {
                    (r.start_node, r.end_node)
                };
                vec![
                    r.id.clone(),
                    model.nodes[r.start_node].id.clone(),
                    model.nodes[r.end_node].id.clone(),
                    format!(
                        "{} → {}",
                        model.nodes[axis_start].id, model.nodes[axis_end].id
                    ),
                    format_number(model.rod_length(r).unwrap_or(0.0)),
                    if r.release_start_moment {
                        "шарнир".into()
                    } else {
                        "жёстко".into()
                    },
                    if r.release_end_moment {
                        "шарнир".into()
                    } else {
                        "жёстко".into()
                    },
                ]
            })
            .collect::<Vec<_>>();
        body.push_str(&table(
            &[
                "Стержень",
                "Начало",
                "Конец",
                "Местная X",
                "L",
                "Начало M",
                "Конец M",
            ],
            &rows,
        ));
        let rid = images.len() + 2;
        images.push(("frame.png".into(), render_fem_scheme_png(model, input)?));
        body.push_str(&fem_image_paragraph(rid, "Геометрия рамы"));
    }
    if sections.loads {
        body.push_str(&heading("Опоры, жёсткости и нагрузки", 1));
        if result.stiffness_mode == StiffnessMode::Determinate {
            body.push_str(&paragraph("Рама статически определима: эпюры и реакции получены без задания EA и EI. Аналитическая жёсткость остаётся в основном расчёте перемещений.", None, false));
        } else if result.stiffness_mode == StiffnessMode::Relative {
            body.push_str(&paragraph("E задан коэффициентом при общем E₀. Механические усилия и реакции найдены по относительным жёсткостям kₑA и kₑI; перемещения МКЭ являются коэффициентами при 1/E₀, а не численными перемещениями.", None, false));
        }
        let rows = input
            .nodes
            .iter()
            .map(|n| {
                vec![
                    n.id.clone(),
                    n.support.label().into(),
                    if matches!(n.support, SupportKind::Roller | SupportKind::Guided) {
                        format_number(n.normal_deg)
                    } else {
                        "—".into()
                    },
                    format_number(n.fx),
                    format_number(n.fy),
                    format_number(n.mz),
                ]
            })
            .collect::<Vec<_>>();
        body.push_str(&table(
            &["Точка", "Опора", "Нормаль, °", "Fₓ", "Fᵧ", "Mᶻ"],
            &rows,
        ));
        let rows = input
            .members
            .iter()
            .enumerate()
            .map(|(index, m)| {
                let ei = {
                    let (value, numeric) = model.effective_member_ei(&model.rods[index], m.ei)?;
                    if numeric {
                        let fem_ei = if model.rods[index].stiffness_preset_id.is_some() {
                            value * 1.0e-4
                        } else {
                            value
                        };
                        format_number(fem_ei)
                    } else {
                        let base = model.rods[index]
                            .stiffness_preset_id
                            .and_then(|id| {
                                model
                                    .stiffness_presets
                                    .iter()
                                    .find(|preset| preset.id == id)
                            })
                            .map_or("EI₀", |preset| {
                                if preset.all_analytical {
                                    "E₀I₀"
                                } else {
                                    "E₀"
                                }
                            });
                        format!("{} · {base}", format_number(value))
                    }
                };
                let ea = {
                    let (value, numeric) = model.effective_member_ea(&model.rods[index], m.ea)?;
                    if numeric {
                        format_number(value)
                    } else if let Some(id) = model.rods[index].stiffness_preset_id {
                        let base = if model
                            .stiffness_presets
                            .iter()
                            .any(|preset| preset.id == id && preset.all_analytical)
                        {
                            "E₀A₀"
                        } else {
                            "E₀"
                        };
                        format!("{} · {base}", format_number(value))
                    } else {
                        "—".into()
                    }
                };
                Ok(vec![
                    m.id.clone(),
                    ea,
                    ei,
                    format_number(m.qx),
                    format_number(m.qy),
                ])
            })
            .collect::<Result<Vec<_>, String>>()?;
        body.push_str(&table(
            &["Стержень", "EA", "EI расчётное", "qₓ", "qᵧ"],
            &rows,
        ));
        let rows = input
            .members
            .iter()
            .flat_map(|m| {
                m.point_loads.iter().map(move |p| {
                    vec![
                        m.id.clone(),
                        format_number(p.xi),
                        format_number(p.fx),
                        format_number(p.fy),
                        format_number(p.mz),
                    ]
                })
            })
            .collect::<Vec<_>>();
        if !rows.is_empty() {
            body.push_str(&caption("Сосредоточенные воздействия на стержнях"));
            body.push_str(&table(&["Стержень", "x/L", "Fₓ", "Fᵧ", "Mᶻ"], &rows));
        }
    }
    if sections.stability {
        body.push_str(&heading("Проверка расчётной модели", 1));
        body.push_str(&paragraph(&format!(
            "Всего степеней свободы: {}. Связей: {}. Свободных степеней свободы: {}. Матрица расчёта невырождена для заданных опор.",
            result.total_dof, result.constraints, result.total_dof - result.constraints,
        ), None, false));
    }
    let actual_active = input
        .nodes
        .iter()
        .any(|n| n.fx != 0.0 || n.fy != 0.0 || n.mz != 0.0)
        || input.members.iter().any(|m| {
            m.qx != 0.0
                || m.qy != 0.0
                || m.point_loads
                    .iter()
                    .any(|p| p.fx != 0.0 || p.fy != 0.0 || p.mz != 0.0)
        });
    if sections.reactions && (actual_active || !result.units.is_empty()) {
        body.push_str(&heading("Опорные реакции", 1));
        if actual_active {
            append_fem_reactions(
                &mut body,
                model,
                input,
                "Грузовая система",
                &result.actual,
                None,
            );
        }
        for unit in &result.units {
            append_fem_reactions(
                &mut body,
                model,
                input,
                &format!("Единичная система {}", unit.component.label()),
                &unit.result,
                Some(unit.component),
            );
        }
    }
    if sections.actual_diagrams && actual_active {
        body.push_str(&heading("Эпюры грузовой системы", 1));
        for quantity in [FemQuantity::Moment, FemQuantity::Normal, FemQuantity::Shear] {
            append_fem_diagram(
                &mut body,
                &mut images,
                model,
                &result.actual,
                quantity,
                "Грузовая система",
            )?;
        }
    }
    if sections.unit_diagrams && !result.units.is_empty() {
        body.push_str(&heading("Единичные эпюры для основного расчёта", 1));
        for unit in &result.units {
            for quantity in [FemQuantity::Moment, FemQuantity::Normal] {
                append_fem_diagram(
                    &mut body,
                    &mut images,
                    model,
                    &unit.result,
                    quantity,
                    &format!("Единичная система {}", unit.component.label()),
                )?;
            }
        }
    }
    body.push_str(r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1008" w:right="1008" w:bottom="1008" w:left="1008"/></w:sectPr>"#);
    let document_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body>{body}</w:body></w:document>"#
    );
    let mut relationships = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
    );
    for (i, (name, _)) in images.iter().enumerate() {
        relationships.push_str(&format!(r#"<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/{}"/>"#, i + 2, name));
    }
    relationships.push_str("</Relationships>");
    let mut archive = StoredZip::default();
    archive.add("[Content_Types].xml", content_types_xml().as_bytes());
    archive.add("_rels/.rels", package_relationships_xml().as_bytes());
    archive.add("docProps/core.xml", core_properties_xml().as_bytes());
    archive.add("docProps/app.xml", app_properties_xml().as_bytes());
    archive.add("word/document.xml", document_xml.as_bytes());
    archive.add("word/_rels/document.xml.rels", relationships.as_bytes());
    archive.add("word/styles.xml", styles_xml().as_bytes());
    for (name, bytes) in images {
        archive.add(&format!("word/media/{name}"), &bytes);
    }
    archive.finish()
}

/// Подробный отчёт метода сил по принятой пользователем основной системе.
/// Единичные схемы и эпюры приводятся один раз для каждого неизвестного.
pub fn build_force_method_word_report(
    model: &StructuralModel,
    input: &FemProject,
    result: &ForceMethodResult,
) -> Result<Vec<u8>, String> {
    build_force_method_word_report_with_diagrams(model, input, result, &[])
}

pub fn build_force_method_word_report_with_diagrams(
    model: &StructuralModel,
    input: &FemProject,
    result: &ForceMethodResult,
    diagrams: &[ForceReportDiagram],
) -> Result<Vec<u8>, String> {
    let mut body = String::new();
    let mut images: Vec<(String, Vec<u8>)> = Vec::new();
    append_force_method_sections(&mut body, &mut images, model, input, result, true, diagrams)?;
    package_force_method_docx(body, images)
}

fn append_force_method_sections(
    body: &mut String,
    images: &mut Vec<(String, Vec<u8>)>,
    model: &StructuralModel,
    input: &FemProject,
    result: &ForceMethodResult,
    standalone: bool,
    diagrams: &[ForceReportDiagram],
) -> Result<(), String> {
    model.validate()?;
    if !input.is_aligned(model)
        || !result.primary_input.is_aligned(&result.primary_model)
        || result.primary_model.rods.len() != model.rods.len() + result.section_cuts.len()
        || result.section_cuts.iter().any(|cut| {
            cut.rod_index >= model.rods.len()
                || cut.left_rod != cut.rod_index
                || cut.right_rod >= result.primary_model.rods.len()
                || cut.left_node >= result.primary_model.nodes.len()
                || cut.right_node >= result.primary_model.nodes.len()
        })
    {
        return Err("схема метода сил не соответствует текущему проекту".into());
    }
    let (stiffness_model, stiffness_input) = if result.section_cuts.is_empty() {
        (model, input)
    } else {
        (&result.primary_model, &result.primary_input)
    };
    if result.actions.len() != result.unit_cases.len()
        || result.actions.len() != result.equations.len()
        || result.actions.len() != result.redundants.len()
    {
        return Err("результат метода сил неполон".into());
    }
    let mut selected_input = input.clone();
    if !result.included_force {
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
    if standalone {
        body.push_str(&paragraph(
            "Расчёт плоской рамы методом сил",
            Some("Title"),
            true,
        ));
    } else {
        body.push_str(page_break());
        body.push_str(&heading("Расчёт методом сил", 1));
    }
    body.push_str(&paragraph(
        &format!(
            "Степень статической неопределимости: {}. Основная система выбрана вручную; число заменяющих действий: {}.",
            result.original_redundancy,
            result.actions.len()
        ),
        None,
        false,
    ));
    body.push_str(&paragraph(
        &format!(
            "Выбранные воздействия: силовое — {}, температурное — {}, кинематическое — {}.",
            if result.included_force {
                "да"
            } else {
                "нет"
            },
            if result.included_thermal {
                "да"
            } else {
                "нет"
            },
            if result.included_kinematic {
                "да"
            } else {
                "нет"
            }
        ),
        None,
        false,
    ));
    body.push_str(&paragraph(
        if result.educational_rounding {
            "Учебный расчёт: интегралы по участкам вычисляются из полиномов с полной точностью; вклад каждого участка умножается на EI_ref и округляется до двух знаков. Вклады стержней суммируются из уже округлённых участков. Далее до двух знаков округляются сумма вкладов и каждый шаг решения канонических уравнений. Ниже показаны также невязки по исходным неокруглённым интегралам."
        } else {
            "Вычисления выполнены с полной внутренней точностью; значения в отчёте форматируются для чтения."
        },
        None,
        false,
    ));
    if result.educational_rounding {
        body.push_str(&paragraph(
            &format!(
                "EI_ref = {}. Все канонические уравнения умножены на EI_ref до округления коэффициентов; неизвестные Xᵢ от такого общего множителя не меняются.",
                method_precise_number(result.flexibility_scale)
            ),
            None,
            false,
        ));
    }
    let ei_rows = stiffness_model
        .rods
        .iter()
        .enumerate()
        .filter(|(index, _)| !result.cut_members.contains(index))
        .map(|(index, rod)| {
            let (value, numeric) = effective_ei(stiffness_model, stiffness_input, index)?;
            Ok(vec![
                rod.id.clone(),
                if numeric {
                    format_number(value)
                } else {
                    format!(
                        "{} · {}",
                        format_number(value),
                        if let Some(id) = rod.stiffness_preset_id {
                            if stiffness_model
                                .stiffness_presets
                                .iter()
                                .any(|preset| preset.id == id && preset.all_analytical)
                            {
                                "E₀I₀"
                            } else {
                                "E₀"
                            }
                        } else {
                            "EI₀"
                        }
                    )
                },
                if rod.stiffness_preset_id.is_some() {
                    "Набор E/A/I".to_string()
                } else if rod.rigidity_preset_id.is_some() {
                    let preset = stiffness_model.rigidity_value(rod, Rigidity::Symbolic)?;
                    if preset.numeric {
                        "Численный набор EI".to_string()
                    } else if stiffness_input.members[index].ei > 0.0 {
                        "Коэффициент набора × базовое EI".to_string()
                    } else {
                        "Аналитический набор EI".to_string()
                    }
                } else if stiffness_input.members[index].ei > 0.0 {
                    "Численное EI МКЭ".to_string()
                } else {
                    "Коэффициент стержня".to_string()
                },
            ])
        })
        .collect::<Result<Vec<_>, String>>()?;
    body.push_str(&heading("Принятые EI стержней", 2));
    body.push_str(&table(
        &["Стержень", "EI в методе сил", "Источник"],
        &ei_rows,
    ));
    if stiffness_model
        .rods
        .iter()
        .enumerate()
        .filter(|(index, _)| !result.cut_members.contains(index))
        .all(|(index, _)| {
            effective_ei(stiffness_model, stiffness_input, index).is_ok_and(|(_, numeric)| !numeric)
        })
    {
        let active_rods = stiffness_model
            .rods
            .iter()
            .enumerate()
            .filter(|(index, _)| !result.cut_members.contains(index))
            .map(|(_, rod)| rod)
            .collect::<Vec<_>>();
        let base = if active_rods.iter().all(|rod| {
            rod.stiffness_preset_id.is_some_and(|id| {
                stiffness_model
                    .stiffness_presets
                    .iter()
                    .any(|preset| preset.id == id && preset.all_analytical)
            })
        }) {
            "E₀I₀"
        } else if active_rods
            .iter()
            .all(|rod| rod.stiffness_preset_id.is_some())
        {
            "E₀"
        } else {
            "EI₀"
        };
        body.push_str(&paragraph(
            &format!("При аналитической жёсткости коэффициенты податливости δᵢⱼ и силовые свободные члены ΔᵢP имеют общий множитель 1/{base}. Температурные и кинематические свободные члены этого множителя не имеют: после умножения уравнения на {base} их вклад записывается с множителем {base}."),
            None,
            false,
        ));
    }

    if standalone {
        body.push_str(&heading("1. Исходная схема", 1));
        body.push_str(&paragraph(
            "Глобальные оси: X направлена вправо, Y — вверх, положительный момент — против часовой стрелки. Стрелки реакций показаны по фактическому направлению, значения ниже — знаковые проекции на глобальные оси.",
            None,
            false,
        ));
        let physical = &result.final_case;
        append_method_image(
            body,
            images,
            "Исходная схема и численная часть реакций",
            render_unified_scheme_png(model, &selected_input, physical)?,
        );
        if !result.section_cuts.is_empty() {
            body.push_str(&paragraph(
                "Узловой баланс итоговой системы показан по двум временным частям разрезанного стержня; их внутренние действия взаимно уравновешиваются.",
                None,
                false,
            ));
        }
        append_fem_reactions(
            body,
            stiffness_model,
            stiffness_input,
            "Итоговые реакции численного вклада",
            physical,
            None,
        );
        append_method_global_equilibrium(body, model, &selected_input, physical);
    }

    body.push_str(&heading("2. Основная система", 1));
    body.push_str(&paragraph(
        "Каждая снятая связь заменена неизвестным усилием Xᵢ. Разрез внутреннего шарнира образует два независимых узла с одинаковыми координатами; силы на их сторонах равны по модулю и противоположны. На изображении совпадающие узлы накладываются друг на друга, поэтому состав ветвей указан в таблице.",
        None,
        false,
    ));
    if !result.cut_members.is_empty() {
        body.push_str(&paragraph(
            "Разрезанный двухшарнирный стержень в основной и единичных системах не передаёт усилия и заменён парой равных противоположных осевых сил. Механический вклад L/EA не вводится, а X допускает оба знака. Если на стержне задана температура, его свободное удлинение αt₀L входит в свободный член уравнения для этой пары сил. Результат может отличаться от МКЭ, где стержню задана конечная EA.",
            None,
            false,
        ));
        for &index in &result.cut_members {
            let rod = &result.primary_model.rods[index];
            let start = &result.primary_model.nodes[rod.start_node].id;
            let end = &result.primary_model.nodes[rod.end_node].id;
            body.push_str(&paragraph(
                &format!("Стержень {} ({}–{}) разрезан; положительная сила X направлена от {} к {} в начале и от {} к {} в конце.", rod.id, start, end, start, end, end, start),
                None,
                false,
            ));
        }
    }
    if !result.section_cuts.is_empty() {
        body.push_str(&paragraph(
            "Полный разрез обычного стержня выполнен во временной основной системе. Обе части сохраняют жёсткость и нагрузки исходного стержня и участвуют в перемножении эпюр. Сечение заменено тремя парами равных противоположных действий: Fₓ, Fᵧ и Mᶻ. Положительные направления заданы в глобальных осях.",
            None,
            false,
        ));
        for cut in &result.section_cuts {
            let original = &model.rods[cut.rod_index].id;
            let left = &result.primary_model.rods[cut.left_rod].id;
            let right = &result.primary_model.rods[cut.right_rod].id;
            body.push_str(&paragraph(
                &format!("Стержень {original}: сечение ξ = {}; части {left} и {right} встречаются в узлах {} и {}. Одинаковые координаты узлов обозначают разные стороны разреза.",
                    method_precise_number(cut.position),
                    result.primary_model.nodes[cut.left_node].id,
                    result.primary_model.nodes[cut.right_node].id),
                None,
                false,
            ));
        }
    }
    append_method_image(
        body,
        images,
        "Основная система и положительные направления всех неизвестных Xᵢ",
        render_method_primary_actions_png(
            &result.primary_model,
            &result.primary_input,
            &result.actions,
            &result.cut_members,
            &result.section_cuts,
        )?,
    );
    append_method_image(
        body,
        images,
        "Основная система под заданной нагрузкой",
        render_unified_scheme_png_with_inactive_members(
            &result.primary_model,
            &result.primary_input,
            &result.primary_actual,
            &result.cut_members,
        )?,
    );
    append_fem_reactions(
        body,
        &result.primary_model,
        &result.primary_input,
        "Реакции основной системы от заданной нагрузки",
        &result.primary_actual,
        None,
    );
    append_method_global_equilibrium(
        body,
        &result.primary_model,
        &result.primary_input,
        &result.primary_actual,
    );
    let support_rows = result
        .primary_model
        .nodes
        .iter()
        .zip(&result.primary_input.nodes)
        .map(|(node, data)| {
            vec![
                node.id.clone(),
                format!(
                    "({}, {})",
                    format_number(node.position.x),
                    format_number(node.position.y)
                ),
                data.support.label().into(),
            ]
        })
        .collect::<Vec<_>>();
    body.push_str(&table(
        &["Узел", "(X, Y)", "Опора основной системы"],
        &support_rows,
    ));
    let rod_rows = result
        .primary_model
        .rods
        .iter()
        .enumerate()
        .map(|(index, rod)| {
            vec![
                rod.id.clone(),
                result.primary_model.nodes[rod.start_node].id.clone(),
                result.primary_model.nodes[rod.end_node].id.clone(),
                if rod.release_start_moment {
                    "да"
                } else {
                    "нет"
                }
                .into(),
                if rod.release_end_moment {
                    "да"
                } else {
                    "нет"
                }
                .into(),
                if result.cut_members.contains(&index) {
                    "разрезан"
                } else if result.section_cuts.iter().any(|cut| cut.left_rod == index) {
                    "часть до сечения"
                } else if result.section_cuts.iter().any(|cut| cut.right_rod == index) {
                    "часть после сечения"
                } else {
                    "стержень"
                }
                .into(),
            ]
        })
        .collect::<Vec<_>>();
    body.push_str(&table(
        &[
            "Стержень",
            "Начало",
            "Конец",
            "M освоб. в начале",
            "M освоб. в конце",
            "Состояние",
        ],
        &rod_rows,
    ));
    let action_rows = result
        .actions
        .iter()
        .enumerate()
        .flat_map(|(index, action)| {
            action.applied.iter().map(move |load| {
                vec![
                    format!("X{}: {}", index + 1, action.label),
                    result.primary_model.nodes[load.node].id.clone(),
                    format_number(load.fx),
                    format_number(load.fy),
                    format_number(load.mz),
                ]
            })
        })
        .collect::<Vec<_>>();
    body.push_str(&table(
        &["Действие", "Узел", "Fₓ", "Fᵧ", "Mᶻ"],
        &action_rows,
    ));

    let quantities = [FemQuantity::Moment, FemQuantity::Normal, FemQuantity::Shear];
    if result.included_force {
        body.push_str(&heading("3. Грузовые эпюры основной системы", 1));
        for quantity in quantities {
            append_method_diagram(
                body,
                images,
                &result.primary_model,
                &result.primary_actual,
                quantity,
                "Грузовая система P",
                method_diagram_override(diagrams, 0, 0, quantity),
            )?;
        }
    }

    body.push_str(&heading("4. Единичные заменяющие системы", 1));
    for (index, (action, case)) in result.actions.iter().zip(&result.unit_cases).enumerate() {
        body.push_str(&heading(
            &format!("X{}: {} = 1", index + 1, action.label),
            2,
        ));
        let mut unit_input = result.primary_input.clone();
        for node in &mut unit_input.nodes {
            node.fx = 0.0;
            node.fy = 0.0;
            node.mz = 0.0;
        }
        for member in &mut unit_input.members {
            member.qx = 0.0;
            member.qy = 0.0;
            member.point_loads.clear();
        }
        for load in &action.applied {
            let node = &mut unit_input.nodes[load.node];
            node.fx += load.fx;
            node.fy += load.fy;
            node.mz += load.mz;
        }
        append_method_image(
            body,
            images,
            &format!("Единичные силы для X{}", index + 1),
            render_unified_scheme_png_with_inactive_members(
                &result.primary_model,
                &unit_input,
                case,
                &result.cut_members,
            )?,
        );
        append_fem_reactions(
            body,
            &result.primary_model,
            &unit_input,
            &format!("Реакции единичной системы X{}", index + 1),
            case,
            None,
        );
        append_method_global_equilibrium(body, &result.primary_model, &unit_input, case);
        for quantity in [FemQuantity::Moment, FemQuantity::Normal, FemQuantity::Shear] {
            append_method_diagram(
                body,
                images,
                &result.primary_model,
                case,
                quantity,
                &format!("Единичная система X{}", index + 1),
                method_diagram_override(diagrams, 1, index, quantity),
            )?;
        }
    }

    body.push_str(&heading("5. Канонические уравнения", 1));
    body.push_str(&paragraph(
        if result.used_axial {
            "δᵢⱼ = Σ[∫ MᵢMⱼ/(EI) dx + ∫ NᵢNⱼ/(EA) dx]; ΔᵢP вычисляется аналогично по грузовым эпюрам."
        } else {
            "δᵢⱼ = Σ∫ MᵢMⱼ/(EI) dx; ΔᵢP = Σ∫ MᵢMₚ/(EI) dx. Продольная деформация в данной постановке не учитывается."
        },
        None,
        false,
    ));
    if result.educational_rounding {
        body.push_str(&paragraph(
            "В таблицах ниже δ′ᵢⱼ = EI_ref·δᵢⱼ и Δ′ᵢP = EI_ref·ΔᵢP. Температурный и кинематический свободные члены показаны отдельно.",
            None,
            false,
        ));
    }
    for (row, equation) in result.equations.iter().enumerate() {
        let formula = equation
            .coefficients
            .iter()
            .enumerate()
            .map(|(col, coefficient)| {
                format!(
                    "({})·{}{}",
                    method_number(*coefficient, result.educational_rounding),
                    if result.canonical_rhs_scale == 1.0 {
                        "X"
                    } else {
                        "Y"
                    },
                    col + 1
                )
            })
            .collect::<Vec<_>>()
            .join(" + ");
        body.push_str(&calculation_paragraph(&format!(
            "Уравнение {}: Σδ{}j·Xj + Δ{}P + Δ{}t + Δ{}c + Δ{}t,α = 0. Вклады: Δ{}P = {}, Δ{}t = {}, Δ{}c = {}, Δ{}t,α = {}·α₀{}.",
            row + 1,
            row + 1, row + 1, row + 1, row + 1, row + 1,
            row + 1, method_precise_number(result.raw_force_terms[row]),
            row + 1, method_precise_number(result.raw_thermal_terms[row]),
            row + 1, method_precise_number(result.raw_kinematic_terms[row]),
            row + 1, method_precise_number(result.raw_symbolic_thermal_terms[row]),
            result.symbolic_ei_base
        )));
        body.push_str(&calculation_paragraph(&format!(
            "Численная система, строка {}: {} + ({}) = 0{}.",
            row + 1,
            formula,
            method_number(equation.free_term, result.educational_rounding),
            if result.canonical_rhs_scale == 1.0 {
                String::new()
            } else {
                format!(
                    "; Yᵢ = {}·Xᵢ",
                    method_precise_number(result.canonical_rhs_scale)
                )
            }
        )));
    }

    if result.canonical_rhs_scale != 1.0 {
        body.push_str(&paragraph(&format!(
            "Для учебного решения правую часть численной системы и неизвестные умножили на {}: Yᵢ = {}·Xᵢ. После решения Xᵢ = Yᵢ/{}.",
            method_precise_number(result.canonical_rhs_scale),
            method_precise_number(result.canonical_rhs_scale),
            method_precise_number(result.canonical_rhs_scale)), None, false));
    }

    body.push_str(&heading("6. Перемножение эпюр", 1));
    let product_context = MethodProductContext {
        model: stiffness_model,
        input: stiffness_input,
        scale: result.flexibility_scale,
        include_axial: result.used_axial,
        educational: result.educational_rounding,
    };
    for (row, columns) in result.terms.iter().enumerate() {
        for (col, rod_terms) in columns.iter().enumerate() {
            if col == result.actions.len() && !result.included_force {
                continue;
            }
            let title = if col == result.actions.len() {
                format!("Δ{}P = Σ вкладов", row + 1)
            } else {
                format!("δ{}{} = Σ вкладов", row + 1, col + 1)
            };
            body.push_str(&heading(&title, 2));
            let rows = rod_terms
                .iter()
                .map(|term| {
                    vec![
                        term.rod_id.clone(),
                        method_number(term.bending, result.educational_rounding),
                        method_number(term.axial, result.educational_rounding),
                        method_number(term.total, result.educational_rounding),
                    ]
                })
                .collect::<Vec<_>>();
            body.push_str(&table(
                &["Стержень", "Изгиб", "Осевой вклад", "Итого"],
                &rows,
            ));
            let left = &result.unit_cases[row];
            let right = if col == result.actions.len() {
                &result.primary_actual
            } else {
                &result.unit_cases[col]
            };
            for term in rod_terms {
                let rod_index = stiffness_model
                    .rods
                    .iter()
                    .position(|rod| rod.id == term.rod_id)
                    .ok_or_else(|| format!("стержень {} не найден в модели", term.rod_id))?;
                body.push_str(&method_piecewise_product_details(
                    &left.members[rod_index],
                    &right.members[rod_index],
                    rod_index,
                    term,
                    &product_context,
                )?);
            }
            let value = if col == result.actions.len() {
                result.equations[row].free_term
            } else {
                result.equations[row].coefficients[col]
            };
            body.push_str(&calculation_paragraph(&format!(
                "{} = {}.",
                title.split(' ').next().unwrap_or("Коэффициент"),
                method_number(value, result.educational_rounding)
            )));
        }
    }

    if result.included_thermal {
        body.push_str(&heading("Температурные свободные члены", 2));
        body.push_str(&paragraph("Δᵢt = Σα[(Δt/h)·ΩMᵢ + t₀·ΩNᵢ]. Для удалённого двухшарнирного стержня вместо ΩNᵢ берётся длина L: его свободное удлинение равно αt₀L. Символический коэффициент α₀ записан отдельно от численного вклада.", None, false));
        for (index, terms) in result.thermal_terms.iter().enumerate() {
            let rows = terms
                .iter()
                .map(|term| {
                    vec![
                        if term.removed_member {
                            format!("{} (удалён)", term.rod_id)
                        } else {
                            term.rod_id.clone()
                        },
                        method_precise_number(term.upper_or_left),
                        method_precise_number(term.lower_or_right),
                        method_precise_number(term.section_height),
                        method_precise_number(term.moment_area),
                        method_precise_number(term.normal_area),
                        method_precise_number(term.bending),
                        method_precise_number(term.axial),
                        format!(
                            "{}{}",
                            method_precise_number(term.contribution),
                            if term.symbolic_alpha { "·α₀" } else { "" }
                        ),
                    ]
                })
                .collect::<Vec<_>>();
            body.push_str(&heading(&format!("Δ{}t", index + 1), 3));
            body.push_str(&table(
                &[
                    "Стержень",
                    "t₁",
                    "t₂",
                    "h",
                    "ΩMᵢ",
                    "ΩNᵢ / L",
                    "Изгиб",
                    "Ось",
                    "Вклад",
                ],
                &rows,
            ));
            body.push_str(&calculation_paragraph(&format!(
                "Δ{}t = {} + {}·α₀.",
                index + 1,
                method_precise_number(result.raw_thermal_terms[index]),
                method_precise_number(result.raw_symbolic_thermal_terms[index])
            )));
            if result.educational_rounding {
                for term in terms {
                    let scale = result.flexibility_scale
                        * if term.symbolic_alpha {
                            result.symbolic_rhs_scale
                        } else {
                            result.thermal_rhs_scale
                        };
                    body.push_str(&calculation_paragraph(&format!(
                        "{}: после умножения вклада на {} и округления получено {:.2}{}.",
                        term.rod_id,
                        method_precise_number(scale),
                        (term.contribution * scale * 100.0).round() / 100.0,
                        if term.symbolic_alpha { "·α₀" } else { "" }
                    )));
                }
                body.push_str(&calculation_paragraph(&format!(
                    "Сумма учебных записей отдельных температурных систем: {:.2} + {:.2}·α₀.",
                    result.recorded_thermal_terms[index],
                    result.recorded_symbolic_thermal_terms[index]
                )));
            }
        }
    }
    if result.included_kinematic {
        body.push_str(&heading("Свободные члены от смещений опор", 2));
        body.push_str(&paragraph("Δᵢc = −ΣR̄ᵢₖcₖ. Для освобождённой связи обобщённая реакция восстановлена из заменяющего единичного действия.", None, false));
        for (index, terms) in result.kinematic_terms.iter().enumerate() {
            let rows = terms
                .iter()
                .map(|term| {
                    vec![
                        term.node_id.clone(),
                        term.direction.symbol().into(),
                        method_precise_number(term.displacement),
                        method_precise_number(term.unit_reaction),
                        method_precise_number(term.contribution),
                    ]
                })
                .collect::<Vec<_>>();
            body.push_str(&heading(&format!("Δ{}c", index + 1), 3));
            body.push_str(&table(
                &["Опора", "Направление", "cₖ", "R̄ᵢₖ", "−R̄ᵢₖcₖ"],
                &rows,
            ));
            body.push_str(&calculation_paragraph(&format!(
                "Δ{}c = {}.",
                index + 1,
                method_precise_number(result.raw_kinematic_terms[index])
            )));
            if result.educational_rounding {
                let scale = result.flexibility_scale * result.kinematic_rhs_scale;
                for term in terms {
                    body.push_str(&calculation_paragraph(&format!(
                        "{} ({}): после умножения вклада на {} и округления получено {:.2}.",
                        term.node_id,
                        term.direction.symbol(),
                        method_precise_number(scale),
                        (term.contribution * scale * 100.0).round() / 100.0
                    )));
                }
                body.push_str(&calculation_paragraph(&format!(
                    "Сумма учебных записей отдельной кинематической системы: {:.2}.",
                    result.recorded_kinematic_terms[index]
                )));
            }
        }
    }

    body.push_str(&heading("7. Решение канонической системы", 1));
    if result
        .equations
        .iter()
        .any(|equation| equation.free_term.abs() > 1e-14)
    {
        body.push_str(&method_gaussian_details(result)?);
    } else {
        body.push_str(&paragraph("Численная свободная часть равна нулю; соответствующие неизвестные равны нулю. Ниже решаются выбранные символические части.", None, false));
    }
    let mut additional_systems: Vec<(&str, &Vec<f64>, &Vec<f64>, f64)> = Vec::new();
    if result.symbolic_ei {
        additional_systems.push((
            "Температурный коэффициент при общей жёсткости",
            &result.recorded_thermal_terms,
            &result.thermal_redundants,
            result.thermal_rhs_scale,
        ));
        additional_systems.push((
            "Кинематический коэффициент при общей жёсткости",
            &result.recorded_kinematic_terms,
            &result.kinematic_redundants,
            result.kinematic_rhs_scale,
        ));
    }
    additional_systems.push((
        "Температурный коэффициент при символическом α₀",
        &result.recorded_symbolic_thermal_terms,
        &result.symbolic_redundants,
        result.symbolic_rhs_scale,
    ));
    for (title, free, solved, scale) in additional_systems {
        if solved.iter().all(|value| value.abs() <= 1e-14) {
            continue;
        }
        body.push_str(&heading(title, 2));
        let mut channel = result.clone();
        channel.canonical_rhs_scale = scale;
        channel.redundants = solved.clone();
        for (equation, value) in channel.equations.iter_mut().zip(free) {
            equation.free_term = *value;
        }
        body.push_str(&method_gaussian_details(&channel)?);
    }

    body.push_str(&heading("8. Неизвестные и итоговые усилия", 1));
    let unknown_rows = result
        .actions
        .iter()
        .zip(&result.redundants)
        .enumerate()
        .map(|(index, (action, value))| {
            vec![
                format!("X{}", index + 1),
                action.label.clone(),
                format!(
                    "{}{}{}",
                    method_precise_number(*value),
                    if result.stiffness_redundants[index].abs() > 1e-14 {
                        format!(
                            " + ({})·{}",
                            method_precise_number(result.stiffness_redundants[index]),
                            result.symbolic_ei_base
                        )
                    } else {
                        String::new()
                    },
                    if result.symbolic_redundants[index].abs() > 1e-14 {
                        format!(
                            " + ({})·α₀{}",
                            method_precise_number(result.symbolic_redundants[index]),
                            result.symbolic_ei_base
                        )
                    } else {
                        String::new()
                    }
                ),
            ]
        })
        .collect::<Vec<_>>();
    body.push_str(&table(
        &["Неизвестное", "Направление +", "Значение"],
        &unknown_rows,
    ));
    body.push_str(&paragraph(
        "Итоговые усилия получены наложением грузовой системы P и единичных систем с найденными Xᵢ. Символические части показаны отдельными эпюрами коэффициентов; физический результат равен сумме подписанных частей.",
        None,
        false,
    ));
    if !result.section_cuts.is_empty() {
        body.push_str(&paragraph(
            "В итоговых эпюрах части с обозначениями ·L и ·R вместе образуют исходный стержень; координата каждой части отсчитывается от её собственного начала.",
            None,
            false,
        ));
    }
    for quantity in [FemQuantity::Moment, FemQuantity::Normal, FemQuantity::Shear] {
        append_method_diagram(
            body,
            images,
            &result.primary_model,
            &result.final_case,
            quantity,
            "Итоговая система",
            method_diagram_override(diagrams, 2, 0, quantity),
        )?;
    }
    if let Some(case) = &result.stiffness_case {
        for quantity in [FemQuantity::Moment, FemQuantity::Normal, FemQuantity::Shear] {
            append_method_diagram(
                body,
                images,
                &result.primary_model,
                case,
                quantity,
                &format!("Коэффициент итоговой эпюры при {}", result.symbolic_ei_base),
                method_diagram_override(diagrams, 5, 0, quantity),
            )?;
        }
    }
    if let Some(case) = &result.symbolic_case {
        for quantity in [FemQuantity::Moment, FemQuantity::Normal, FemQuantity::Shear] {
            append_method_diagram(
                body,
                images,
                &result.primary_model,
                case,
                quantity,
                &format!(
                    "Коэффициент итоговой эпюры при α₀{}",
                    result.symbolic_ei_base
                ),
                method_diagram_override(diagrams, 6, 0, quantity),
            )?;
        }
    }

    body.push_str(&heading("9. Проверки", 1));
    let mut check_rows = vec![
        vec![
            "Взаимность δᵢⱼ = δⱼᵢ".into(),
            method_precise_number(result.checks.reciprocity_error),
        ],
        vec![
            "Совместность деформаций (максимум)".into(),
            method_precise_number(result.checks.compatibility_error),
        ],
        vec![
            "ΣFₓ численной части".into(),
            method_precise_number(result.checks.force_balance_x),
        ],
        vec![
            "ΣFᵧ численной части".into(),
            method_precise_number(result.checks.force_balance_y),
        ],
        vec![
            "ΣM₀ численной части".into(),
            method_precise_number(result.checks.moment_balance),
        ],
    ];
    for (label, balance) in [
        (
            format!("коэффициента при {}", result.symbolic_ei_base),
            result.checks.stiffness_balance,
        ),
        (
            format!("коэффициента при α₀{}", result.symbolic_ei_base),
            result.checks.symbolic_balance,
        ),
    ] {
        if let Some([fx, fy, mz]) = balance {
            check_rows.extend([
                vec![format!("ΣFₓ {label}"), method_precise_number(fx)],
                vec![format!("ΣFᵧ {label}"), method_precise_number(fy)],
                vec![format!("ΣM₀ {label}"), method_precise_number(mz)],
            ]);
        }
    }
    body.push_str(&table(&["Проверка", "Невязка"], &check_rows));
    if let Some(symmetry) = &result.symmetry {
        body.push_str(&paragraph(
            &format!(
                "Дополнительная проверка симметрии: {}",
                symmetry.description
            ),
            None,
            false,
        ));
    }
    Ok(())
}

fn method_number(value: f64, educational: bool) -> String {
    if educational {
        if value.abs() < 0.005 {
            "0.00".into()
        } else {
            format!("{value:.2}")
        }
    } else {
        format_number(value)
    }
}

fn method_precise_number(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    if value.abs() < 1e-6 || value.abs() >= 1e12 {
        return format!("{value:.12e}");
    }
    let text = format!("{value:.15}");
    text.trim_end_matches('0').trim_end_matches('.').into()
}

fn method_gaussian_details(result: &ForceMethodResult) -> Result<String, String> {
    let n = result.equations.len();
    let mut a = result
        .equations
        .iter()
        .map(|equation| equation.coefficients.clone())
        .collect::<Vec<_>>();
    let mut b = result
        .equations
        .iter()
        .map(|equation| -equation.free_term)
        .collect::<Vec<_>>();
    let educational = result.educational_rounding;
    let scale = a
        .iter()
        .flatten()
        .map(|value| value.abs())
        .fold(0.0_f64, f64::max);
    if n == 0 || a.iter().any(|row| row.len() != n) || scale <= 0.0 {
        return Err("каноническая система для отчёта неполна".into());
    }
    let mut text = String::new();
    text.push_str(&paragraph(
        if result.canonical_rhs_scale == 1.0 {
            "Расширенная матрица составлена из коэффициентов предыдущего раздела: A·X = −Δ. При учебном режиме каждый записываемый шаг округляется до двух знаков."
        } else {
            "Правая часть масштабирована до учебного округления: Yᵢ = s·Xᵢ, A·Y = −sΔ. После решения каждое Yᵢ делится на s."
        },
        None,
        false,
    ));
    for row in 0..n {
        let coefficients = a[row]
            .iter()
            .map(|value| method_number(*value, educational))
            .collect::<Vec<_>>()
            .join("; ");
        text.push_str(&calculation_paragraph(&format!(
            "Строка {}: [{} | {}].",
            row + 1,
            coefficients,
            method_number(b[row], educational)
        )));
    }
    for pivot_col in 0..n {
        let pivot_row = (pivot_col..n)
            .max_by(|&left, &right| {
                a[left][pivot_col]
                    .abs()
                    .total_cmp(&a[right][pivot_col].abs())
            })
            .ok_or("не найдена ведущая строка")?;
        if a[pivot_row][pivot_col].abs() <= scale * 1e-10 {
            return Err("матрица податливости для отчёта вырождена".into());
        }
        if pivot_row != pivot_col {
            a.swap(pivot_row, pivot_col);
            b.swap(pivot_row, pivot_col);
            text.push_str(&calculation_paragraph(&format!(
                "Перестановка строк {} и {} для выбора ведущего элемента.",
                pivot_col + 1,
                pivot_row + 1
            )));
        }
        let pivot_values = a[pivot_col].clone();
        for row in pivot_col + 1..n {
            let raw_factor = a[row][pivot_col] / a[pivot_col][pivot_col];
            let factor = if educational {
                method_round2(raw_factor)
            } else {
                raw_factor
            };
            text.push_str(&calculation_paragraph(&format!(
                "Исключение строки {} по столбцу {}: k = {} / {} = {}{}.",
                row + 1,
                pivot_col + 1,
                method_number(a[row][pivot_col], educational),
                method_number(a[pivot_col][pivot_col], educational),
                method_number(factor, educational),
                if educational {
                    " (округлено)"
                } else {
                    ""
                }
            )));
            a[row][pivot_col] = 0.0;
            for col in pivot_col + 1..n {
                let old = a[row][col];
                let raw_product = factor * pivot_values[col];
                let product = if educational {
                    method_round2(raw_product)
                } else {
                    raw_product
                };
                let raw_new = old - product;
                a[row][col] = if educational {
                    method_round2(raw_new)
                } else {
                    raw_new
                };
                text.push_str(&calculation_paragraph(&format!(
                    "a{}{} = {} − ({})·({}) = {} − ({}) = {}.",
                    row + 1,
                    col + 1,
                    method_number(old, educational),
                    method_number(factor, educational),
                    method_number(pivot_values[col], educational),
                    method_number(old, educational),
                    method_number(product, educational),
                    method_number(a[row][col], educational)
                )));
            }
            let old = b[row];
            let raw_product = factor * b[pivot_col];
            let product = if educational {
                method_round2(raw_product)
            } else {
                raw_product
            };
            let raw_new = old - product;
            b[row] = if educational {
                method_round2(raw_new)
            } else {
                raw_new
            };
            text.push_str(&calculation_paragraph(&format!(
                "b{} = {} − ({})·({}) = {} − ({}) = {}.",
                row + 1,
                method_number(old, educational),
                method_number(factor, educational),
                method_number(b[pivot_col], educational),
                method_number(old, educational),
                method_number(product, educational),
                method_number(b[row], educational)
            )));
        }
    }
    let mut values = vec![0.0; n];
    for row in (0..n).rev() {
        let mut rhs = b[row];
        for col in row + 1..n {
            let old_rhs = rhs;
            let raw_product = a[row][col] * values[col];
            let product = if educational {
                method_round2(raw_product)
            } else {
                raw_product
            };
            let raw_rhs = rhs - product;
            rhs = if educational {
                method_round2(raw_rhs)
            } else {
                raw_rhs
            };
            text.push_str(&calculation_paragraph(&format!(
                "Обратный ход, строка {}: {} − ({})·{}{} = {} − ({}) = {}.",
                row + 1,
                method_number(old_rhs, educational),
                method_number(a[row][col], educational),
                if result.canonical_rhs_scale == 1.0 {
                    "X"
                } else {
                    "Y"
                },
                col + 1,
                method_number(old_rhs, educational),
                method_number(product, educational),
                method_number(rhs, educational)
            )));
        }
        let raw_value = rhs / a[row][row];
        values[row] = if educational {
            method_round2(raw_value)
        } else {
            raw_value
        };
        text.push_str(&calculation_paragraph(&format!(
            "{}{} = {} / {} = {}.",
            if result.canonical_rhs_scale == 1.0 {
                "X"
            } else {
                "Y"
            },
            row + 1,
            method_number(rhs, educational),
            method_number(a[row][row], educational),
            method_number(values[row], educational)
        )));
    }
    if values
        .iter()
        .zip(&result.redundants)
        .any(|(shown, solved)| {
            (*shown / result.canonical_rhs_scale - solved).abs() > 1e-7 * solved.abs().max(1.0)
        })
    {
        return Err("шаги решения в отчёте расходятся с расчётом метода сил".into());
    }
    if result.canonical_rhs_scale != 1.0 {
        for (index, value) in values.iter().enumerate() {
            text.push_str(&calculation_paragraph(&format!(
                "X{} = Y{}/{} = {}.",
                index + 1,
                index + 1,
                method_precise_number(result.canonical_rhs_scale),
                method_precise_number(value / result.canonical_rhs_scale)
            )));
        }
    }
    Ok(text)
}

fn method_round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn method_polynomial(poly: ForcePolynomial) -> String {
    method_expanded_polynomial(&poly.c)
}

fn method_formula_number(value: f64) -> String {
    method_precise_number(value)
}

fn method_product_polynomial(left: ForcePolynomial, right: ForcePolynomial) -> [f64; 5] {
    let mut result = [0.0; 5];
    for (i, a) in left.c.iter().enumerate() {
        for (j, b) in right.c.iter().enumerate() {
            result[i + j] += a * b;
        }
    }
    result
}

fn method_expanded_polynomial(coefficients: &[f64]) -> String {
    let scale = coefficients
        .iter()
        .map(|value| value.abs())
        .fold(0.0, f64::max);
    let terms = coefficients
        .iter()
        .enumerate()
        .filter(|(_, value)| **value != 0.0 && value.abs() > scale * 1e-12)
        .map(|(power, value)| {
            let x = match power {
                0 => "".into(),
                1 => "·x".into(),
                2 => "·x²".into(),
                3 => "·x³".into(),
                4 => "·x⁴".into(),
                _ => format!("·x^{power}"),
            };
            format!("({}){x}", method_formula_number(*value))
        })
        .collect::<Vec<_>>();
    if terms.is_empty() {
        "0".into()
    } else {
        terms.join(" + ")
    }
}

fn method_primitive(coefficients: &[f64]) -> String {
    let scale = coefficients
        .iter()
        .map(|value| value.abs())
        .fold(0.0, f64::max);
    let terms = coefficients
        .iter()
        .enumerate()
        .filter(|(_, value)| **value != 0.0 && value.abs() > scale * 1e-12)
        .map(|(power, value)| {
            let x = match power + 1 {
                1 => "x".into(),
                2 => "x²".into(),
                3 => "x³".into(),
                4 => "x⁴".into(),
                degree => format!("x^{degree}"),
            };
            if power == 0 {
                format!("({})·{x}", method_formula_number(*value))
            } else {
                format!("({})·{x}/{}", method_formula_number(*value), power + 1)
            }
        })
        .collect::<Vec<_>>();
    if terms.is_empty() {
        "0".into()
    } else {
        terms.join(" + ")
    }
}

struct MethodProductContext<'a> {
    model: &'a StructuralModel,
    input: &'a FemProject,
    scale: f64,
    include_axial: bool,
    educational: bool,
}

fn method_piecewise_product_details(
    left: &crate::fem::MemberResult,
    right: &crate::fem::MemberResult,
    rod_index: usize,
    term: &FlexibilityTerm,
    context: &MethodProductContext<'_>,
) -> Result<String, String> {
    let first = PiecewiseMemberForces::from_member(left)?;
    let second = PiecewiseMemberForces::from_member(right)?;
    if left.length != right.length {
        return Err("нельзя перемножить эпюры стержней разной длины".into());
    }
    let rod = &context.model.rods[rod_index];
    let ei = effective_ei(context.model, context.input, rod_index)?.0;
    let ea = effective_ea(context.model, context.input, rod_index)?.0;
    if !ei.is_finite() || ei <= 0.0 {
        return Err(format!("стержень {}: EI некорректно", rod.id));
    }
    if context.include_axial && (!ea.is_finite() || ea <= 0.0) {
        return Err(format!("стержень {}: EA некорректно", rod.id));
    }
    let bending_parts =
        first.integrate_product_parts(&second, ForceQuantity::Moment, ForceQuantity::Moment)?;
    let axial_parts = if context.include_axial {
        Some(first.integrate_product_parts(
            &second,
            ForceQuantity::Normal,
            ForceQuantity::Normal,
        )?)
    } else {
        None
    };
    if term.parts.len() != bending_parts.len()
        || axial_parts
            .as_ref()
            .is_some_and(|parts| parts.len() != bending_parts.len())
    {
        return Err(format!(
            "стержень {}: число участков не совпадает с расчётом ядра",
            rod.id
        ));
    }
    let mut text = String::new();
    let mut bending_raw_sum = 0.0;
    let mut axial_raw_sum = 0.0;
    let mut bending_recorded_sum = 0.0;
    let mut axial_recorded_sum = 0.0;
    let mut total_recorded_sum = 0.0;
    let mut has_piece = false;
    let factor = if context.educational { "EI_ref" } else { "1" };
    for (index, part) in term.parts.iter().enumerate() {
        let raw = &bending_parts[index];
        if (part.start - raw.start).abs() > 1e-10 || (part.end - raw.end).abs() > 1e-10 {
            return Err(format!(
                "стержень {}: границы участков не совпадают",
                rod.id
            ));
        }
        let midpoint = (part.start + part.end) / 2.0;
        let a = first
            .intervals
            .iter()
            .find(|interval| interval.start <= midpoint && midpoint < interval.end)
            .ok_or("не найден участок первой эпюры")?;
        let b = second
            .intervals
            .iter()
            .find(|interval| interval.start <= midpoint && midpoint < interval.end)
            .ok_or("не найден участок второй эпюры")?;
        let m_first = a.polynomial(ForceQuantity::Moment);
        let m_second = b.polynomial(ForceQuantity::Moment);
        let m_product = method_product_polynomial(m_first, m_second);
        let bending = raw.value * context.scale / ei;
        let axial = axial_parts
            .as_ref()
            .map_or(0.0, |parts| parts[index].value * context.scale / ea);
        bending_raw_sum += bending;
        axial_raw_sum += axial;
        bending_recorded_sum += part.bending;
        axial_recorded_sum += part.axial;
        total_recorded_sum += part.total;
        has_piece |= bending != 0.0 || axial != 0.0;
        let mut line = format!(
            "Стержень {}, x ∈ [{}, {}]: Mᵢ(x) = {}; Mⱼ(x) = {}; MᵢMⱼ = {}; {factor}/EI = {}/{}; {factor}/EI · [{}] от {} до {} = {} → {}.",
            rod.id,
            method_precise_number(part.start),
            method_precise_number(part.end),
            method_polynomial(m_first),
            method_polynomial(m_second),
            method_expanded_polynomial(&m_product),
            method_precise_number(context.scale),
            method_precise_number(ei),
            method_primitive(&m_product),
            method_precise_number(part.start),
            method_precise_number(part.end),
            method_formula_number(bending),
            method_number(part.bending, context.educational),
        );
        if context.include_axial {
            let n_first = a.polynomial(ForceQuantity::Normal);
            let n_second = b.polynomial(ForceQuantity::Normal);
            let n_product = method_product_polynomial(n_first, n_second);
            line.push_str(&format!(
                " Nᵢ(x) = {}; Nⱼ(x) = {}; NᵢNⱼ = {}; {factor}/EA = {}/{}; {factor}/EA · [{}] от {} до {} = {} → {}.",
                method_polynomial(n_first),
                method_polynomial(n_second),
                method_expanded_polynomial(&n_product),
                method_precise_number(context.scale),
                method_precise_number(ea),
                method_primitive(&n_product),
                method_precise_number(part.start),
                method_precise_number(part.end),
                method_formula_number(axial),
                method_number(part.axial, context.educational),
            ));
        }
        line.push_str(&format!(
            " Записанный итог участка = {}.",
            method_number(part.total, context.educational)
        ));
        text.push_str(&calculation_paragraph(&line));
    }
    if !has_piece {
        return Ok(String::new());
    }
    let tolerance = 1e-7 * term.total.abs().max(1.0);
    if (bending_recorded_sum - term.bending).abs() > tolerance
        || (axial_recorded_sum - term.axial).abs() > tolerance
        || (total_recorded_sum - term.total).abs() > tolerance
    {
        return Err(format!(
            "стержень {}: вклады участков не совпадают с расчётом ядра",
            rod.id
        ));
    }
    text.push_str(&calculation_paragraph(&format!(
        "Стержень {}: Σ точных участков изгиба = {}; Σ записанных участков изгиба = {}; Σ точных осевых участков = {}; Σ записанных осевых участков = {}; суммарный записанный вклад = {}.",
        rod.id,
        method_formula_number(bending_raw_sum),
        method_number(term.bending, context.educational),
        method_formula_number(axial_raw_sum),
        method_number(term.axial, context.educational),
        method_number(term.total, context.educational),
    )));
    Ok(text)
}

fn append_method_image(
    body: &mut String,
    images: &mut Vec<(String, Vec<u8>)>,
    description: &str,
    bytes: Vec<u8>,
) {
    let rid = images.len() + 2;
    images.push((format!("method_{rid}.png"), bytes));
    body.push_str(&caption(description));
    body.push_str(&fem_image_paragraph(rid, description));
}

fn package_force_method_docx(
    mut body: String,
    images: Vec<(String, Vec<u8>)>,
) -> Result<Vec<u8>, String> {
    body.push_str(r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1008" w:right="1008" w:bottom="1008" w:left="1008"/></w:sectPr>"#);
    let document_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body>{body}</w:body></w:document>"#
    );
    let mut relationships = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
    );
    for (index, (name, _)) in images.iter().enumerate() {
        relationships.push_str(&format!(r#"<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/{}"/>"#, index + 2, name));
    }
    relationships.push_str("</Relationships>");
    let mut archive = StoredZip::default();
    archive.add("[Content_Types].xml", content_types_xml().as_bytes());
    archive.add("_rels/.rels", package_relationships_xml().as_bytes());
    archive.add("docProps/core.xml", core_properties_xml().as_bytes());
    archive.add("docProps/app.xml", app_properties_xml().as_bytes());
    archive.add("word/document.xml", document_xml.as_bytes());
    archive.add("word/_rels/document.xml.rels", relationships.as_bytes());
    archive.add("word/styles.xml", styles_xml().as_bytes());
    for (name, bytes) in images {
        archive.add(&format!("word/media/{name}"), &bytes);
    }
    archive.finish()
}

#[derive(Clone, Copy)]
enum FemQuantity {
    Moment,
    Normal,
    Shear,
}

impl FemQuantity {
    fn label(self) -> &'static str {
        match self {
            Self::Moment => "M",
            Self::Normal => "N",
            Self::Shear => "Q",
        }
    }
    fn value(self, section: SectionForces) -> f64 {
        match self {
            Self::Moment => section.m,
            Self::Normal => section.n,
            Self::Shear => section.q,
        }
    }
    fn color(self) -> Rgb<u8> {
        match self {
            Self::Moment => Rgb([202, 96, 32]),
            Self::Normal => Rgb([128, 73, 170]),
            Self::Shear => Rgb([155, 125, 12]),
        }
    }
}

fn report_clean_number(value: f64) -> String {
    format_number(if value.abs() < 1e-10 { 0.0 } else { value })
}

fn append_fem_reactions(
    body: &mut String,
    model: &StructuralModel,
    input: &FemProject,
    title: &str,
    case: &LoadCaseResult,
    unit: Option<UnitComponent>,
) {
    body.push_str(&heading(title, 2));
    let rows = model
        .nodes
        .iter()
        .zip(&input.nodes)
        .zip(&case.reactions)
        .filter(|((_, data), _)| data.support != SupportKind::Free)
        .map(|((node, data), r)| {
            vec![
                node.id.clone(),
                report_clean_number(r[0]),
                report_clean_number(r[1]),
                report_clean_number(r[2]),
                if matches!(data.support, SupportKind::Roller | SupportKind::Guided) {
                    let angle = data.normal_deg.to_radians();
                    report_clean_number(r[0] * angle.cos() + r[1] * angle.sin())
                } else {
                    "—".into()
                },
            ]
        })
        .collect::<Vec<_>>();
    body.push_str(&table(&["Опора", "Rₓ", "Rᵧ", "Mᶻ", "Rₙ"], &rows));
    body.push_str(&paragraph("Подробный баланс каждого узла: R = Σ усилий на концах примыкающих стержней − P. Нулевые слагаемые показаны.", None, false));
    let rows = case
        .reaction_steps(model, input, unit)
        .into_iter()
        .map(|step| {
            let mut row = vec![step.node_id];
            for i in 0..3 {
                row.push(format!(
                    "{} − {} = {}",
                    report_clean_number(step.member_end_forces[i]),
                    report_clean_number(step.applied_load[i]),
                    report_clean_number(step.reaction[i])
                ));
            }
            row
        })
        .collect::<Vec<_>>();
    body.push_str(&table(
        &["Узел", "Rₓ = ΣFₓ − Pₓ", "Rᵧ = ΣFᵧ − Pᵧ", "Mᶻ = ΣM − Pᶻ"],
        &rows,
    ));
}

fn append_method_global_equilibrium(
    body: &mut String,
    model: &StructuralModel,
    input: &FemProject,
    case: &LoadCaseResult,
) {
    let mut contributions: Vec<(String, [f64; 3])> = Vec::new();
    for ((node, load), reaction) in model.nodes.iter().zip(&input.nodes).zip(&case.reactions) {
        let x = node.position.x;
        let y = node.position.y;
        if reaction.iter().any(|value| value.abs() > 1e-10) {
            contributions.push((
                format!("Реакция {}", node.id),
                [
                    reaction[0],
                    reaction[1],
                    x * reaction[1] - y * reaction[0] + reaction[2],
                ],
            ));
        }
        if load.fx.abs() > 1e-10 || load.fy.abs() > 1e-10 || load.mz.abs() > 1e-10 {
            contributions.push((
                format!("Нагрузка в {}", node.id),
                [load.fx, load.fy, x * load.fy - y * load.fx + load.mz],
            ));
        }
    }
    for (rod, member) in model.rods.iter().zip(&input.members) {
        let start = model.nodes[rod.start_node].position;
        let end = model.nodes[rod.end_node].position;
        let length = (end.x - start.x).hypot(end.y - start.y);
        if member.qx.abs() > 1e-10 || member.qy.abs() > 1e-10 {
            let fx = member.qx * length;
            let fy = member.qy * length;
            let x = (start.x + end.x) / 2.0;
            let y = (start.y + end.y) / 2.0;
            contributions.push((format!("q·L на {}", rod.id), [fx, fy, x * fy - y * fx]));
        }
        for (index, load) in member.point_loads.iter().enumerate() {
            let x = start.x + (end.x - start.x) * load.xi;
            let y = start.y + (end.y - start.y) * load.xi;
            contributions.push((
                format!("Сила/момент {} на {}", index + 1, rod.id),
                [load.fx, load.fy, x * load.fy - y * load.fx + load.mz],
            ));
        }
    }
    let sums = (0..3)
        .map(|column| {
            contributions
                .iter()
                .map(|(_, values)| values[column])
                .sum::<f64>()
        })
        .collect::<Vec<_>>();
    let mut rows = contributions
        .iter()
        .map(|(name, values)| {
            vec![
                name.clone(),
                report_clean_number(values[0]),
                report_clean_number(values[1]),
                report_clean_number(values[2]),
            ]
        })
        .collect::<Vec<_>>();
    rows.push(vec![
        "Σ".into(),
        report_clean_number(sums[0]),
        report_clean_number(sums[1]),
        report_clean_number(sums[2]),
    ]);
    body.push_str(&heading("Уравнения равновесия всей системы", 2));
    body.push_str(&paragraph(
        "Момент M₀ взят относительно начала глобальных осей: M₀ = x·Fᵧ − y·Fₓ + Mᶻ. Для распределённой нагрузки равнодействующая равна q·L и приложена в середине стержня. Таблица округлена для чтения; в уравнениях ниже показаны более точные слагаемые и невязка по исходным значениям.",
        None,
        false,
    ));
    body.push_str(&table(&["Источник", "Fₓ", "Fᵧ", "M₀"], &rows));
    for (column, axis) in ["Fₓ", "Fᵧ", "M₀"].iter().enumerate() {
        let terms = contributions
            .iter()
            .filter(|(_, values)| values[column].abs() > 1e-10)
            .map(|(_, values)| format!("({})", method_precise_number(values[column])))
            .collect::<Vec<_>>();
        body.push_str(&calculation_paragraph(&format!(
            "Σ{} = {} ≈ {}; невязка по исходным значениям = {}.",
            axis,
            if terms.is_empty() {
                "0".into()
            } else {
                terms.join(" + ")
            },
            report_clean_number(sums[column]),
            method_precise_number(sums[column])
        )));
    }
}

fn append_fem_diagram(
    body: &mut String,
    images: &mut Vec<(String, Vec<u8>)>,
    model: &StructuralModel,
    case: &LoadCaseResult,
    quantity: FemQuantity,
    title: &str,
) -> Result<(), String> {
    append_fem_diagram_with_image(body, images, model, case, quantity, title, None)
}

fn method_diagram_override(
    diagrams: &[ForceReportDiagram],
    stage: u8,
    unit_case: usize,
    quantity: FemQuantity,
) -> Option<&[u8]> {
    let field = match quantity {
        FemQuantity::Moment => 0,
        FemQuantity::Normal => 1,
        FemQuantity::Shear => 2,
    };
    diagrams
        .iter()
        .find(|image| image.stage == stage && image.unit_case == unit_case && image.field == field)
        .map(|image| image.png.as_slice())
}

fn append_method_diagram(
    body: &mut String,
    images: &mut Vec<(String, Vec<u8>)>,
    model: &StructuralModel,
    case: &LoadCaseResult,
    quantity: FemQuantity,
    title: &str,
    image: Option<&[u8]>,
) -> Result<(), String> {
    append_fem_diagram_with_image(body, images, model, case, quantity, title, image)
}

fn append_fem_diagram_with_image(
    body: &mut String,
    images: &mut Vec<(String, Vec<u8>)>,
    model: &StructuralModel,
    case: &LoadCaseResult,
    quantity: FemQuantity,
    title: &str,
    image: Option<&[u8]>,
) -> Result<(), String> {
    let heading_text = format!("{title}: эпюра {}", quantity.label());
    body.push_str(&heading(&heading_text, 2));
    let rid = images.len() + 2;
    let name = format!("fem_epure_{}.png", rid);
    let bytes = if let Some(png) = image {
        if png.len() > 16 * 1024 * 1024 || image::guess_format(png).ok() != Some(ImageFormat::Png) {
            return Err("эпюра Qt для отчёта имеет неверный формат или размер".into());
        }
        png.to_vec()
    } else {
        render_fem_epure_png(model, case, quantity)?
    };
    images.push((name, bytes));
    body.push_str(&fem_image_paragraph(rid, &heading_text));
    let rows = model
        .rods
        .iter()
        .zip(&case.members)
        .map(|(rod, member)| {
            vec![
                rod.id.clone(),
                report_clean_number(quantity.value(member.at(0.0))),
                report_clean_number(quantity.value(member.at(member.length / 2.0))),
                report_clean_number(quantity.value(member.at(member.length))),
            ]
        })
        .collect::<Vec<_>>();
    body.push_str(&table(&["Стержень", "x=0", "x=L/2", "x=L"], &rows));
    body.push_str(&paragraph("Подробные формулы усилий в локальной координате x: H(x−a)=0 слева от нагрузки и 1 справа. Приведены характерные сечения и внутренние экстремумы момента.", None, false));
    for (rod, member) in model.rods.iter().zip(&case.members) {
        body.push_str(&heading(
            &format!("Стержень {} · эпюра {}", rod.id, quantity.label()),
            3,
        ));
        body.push_str(&paragraph(
            &format!(
                "L = {}; qₓ = {}; qᵧ = {}; концевые усилия [N₀,Q₀,M₀,Nₗ,Qₗ,Mₗ] = [{}].",
                format_number(member.length),
                format_number(member.qx_local),
                format_number(member.qy_local),
                member
                    .end_forces
                    .iter()
                    .map(|v| format_number(*v))
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            None,
            false,
        ));
        body.push_str(&calculation_paragraph(
            &member.calculation_formulas()[match quantity {
                FemQuantity::Normal => 0,
                FemQuantity::Shear => 1,
                FemQuantity::Moment => 2,
            }],
        ));
        let rows = member
            .calculation_samples()
            .into_iter()
            .map(|(x, value)| vec![x, format_number(quantity.value(value))])
            .collect::<Vec<_>>();
        body.push_str(&table(&["Сечение x", quantity.label()], &rows));
    }
    Ok(())
}

fn has_actual_fem_loads(input: &FemProject) -> bool {
    input
        .nodes
        .iter()
        .any(|node| node.fx != 0.0 || node.fy != 0.0 || node.mz != 0.0)
        || input.members.iter().any(|member| {
            member.qx != 0.0
                || member.qy != 0.0
                || member
                    .point_loads
                    .iter()
                    .any(|load| load.fx != 0.0 || load.fy != 0.0 || load.mz != 0.0)
        })
}

fn has_fem_diagram(case: &LoadCaseResult, quantity: FemQuantity) -> bool {
    case.members.iter().any(|member| {
        (0..=20).any(|i| {
            quantity
                .value(member.at(member.length * f64::from(i) / 20.0))
                .abs()
                > 1e-10
        })
    })
}

fn append_unified_fem_sections(
    body: &mut String,
    images: &mut Vec<(String, Vec<u8>)>,
    model: &StructuralModel,
    input: &FemProject,
    fem: &FemResult,
    effects: EffectsSelection,
) -> Result<(), String> {
    let has_loads = has_actual_fem_loads(input);
    let force_active = effects.force && has_loads;
    let thermal_active = effects.thermal && model.rods.iter().any(|rod| rod.temperature.is_some());
    let kinematic_active = effects.kinematic
        && model
            .supports
            .iter()
            .any(|support| support.displacement.abs() > 1e-12);
    if has_loads {
        body.push_str(page_break());
        body.push_str(&heading("Грузовая система и опорные реакции", 1));
        append_global_fem_equilibrium(body, model, input, fem)?;
        append_fem_reactions(
            body,
            model,
            input,
            "Реакции грузовой системы",
            &fem.actual,
            None,
        );
        body.push_str(&heading("Грузовые эпюры на расчётной схеме", 1));
        for quantity in [FemQuantity::Moment, FemQuantity::Normal, FemQuantity::Shear] {
            append_unified_fem_diagram(
                body,
                images,
                model,
                &fem.actual,
                quantity,
                &format!("Грузовая эпюра {}", quantity.label()),
                None,
            )?;
        }
    }
    if force_active || thermal_active || kinematic_active {
        let mut unit_heading = false;
        for unit in &fem.units {
            let need_moment = (force_active || thermal_active)
                && has_fem_diagram(&unit.result, FemQuantity::Moment);
            let need_normal = (force_active || thermal_active)
                && has_fem_diagram(&unit.result, FemQuantity::Normal);
            if !need_moment && !need_normal && !kinematic_active {
                continue;
            }
            if !unit_heading {
                body.push_str(page_break());
                body.push_str(&heading("Единичные системы искомой точки", 1));
                body.push_str(&paragraph("Для каждого выбранного направления показана одна единичная система. Её эпюры используются во всех соответствующих силовых и температурных расчётах; реакции — в кинематическом расчёте.", None, false));
                unit_heading = true;
            }
            body.push_str(&heading(
                &format!("Единичная система {}", unit.component.label()),
                2,
            ));
            if kinematic_active {
                append_fem_reactions(
                    body,
                    model,
                    input,
                    "Реакции от единичного воздействия",
                    &unit.result,
                    Some(unit.component),
                );
            }
            if need_moment {
                append_unified_fem_diagram(
                    body,
                    images,
                    model,
                    &unit.result,
                    FemQuantity::Moment,
                    "Единичная эпюра момента m",
                    Some((input, unit.component)),
                )?;
            }
            if need_normal {
                append_unified_fem_diagram(
                    body,
                    images,
                    model,
                    &unit.result,
                    FemQuantity::Normal,
                    "Единичная эпюра продольной силы n",
                    Some((input, unit.component)),
                )?;
            }
        }
    }
    Ok(())
}

fn append_unified_fem_diagram(
    body: &mut String,
    images: &mut Vec<(String, Vec<u8>)>,
    model: &StructuralModel,
    case: &LoadCaseResult,
    quantity: FemQuantity,
    title: &str,
    unit: Option<(&FemProject, UnitComponent)>,
) -> Result<(), String> {
    if !has_fem_diagram(case, quantity) {
        return Ok(());
    }
    body.push_str(&heading(title, 2));
    let image = render_fem_epure_png(model, case, quantity)?;
    let image = if let Some((input, component)) = unit {
        draw_unit_load_on_epure(model, input, component, image)?
    } else {
        image
    };
    let rid = images.len() + 2;
    images.push((format!("diagram_{rid}.png"), image));
    body.push_str(&fem_image_paragraph(rid, title));
    let rows = model
        .rods
        .iter()
        .zip(&case.members)
        .map(|(rod, member)| {
            vec![
                rod.id.clone(),
                format_number(quantity.value(member.at(0.0))),
                format_number(quantity.value(member.at(member.length / 2.0))),
                format_number(quantity.value(member.at(member.length))),
            ]
        })
        .collect::<Vec<_>>();
    body.push_str(&table(&["Стержень", "Начало", "Середина", "Конец"], &rows));
    Ok(())
}

fn append_global_fem_equilibrium(
    body: &mut String,
    model: &StructuralModel,
    input: &FemProject,
    fem: &FemResult,
) -> Result<(), String> {
    let reference = model.nodes.first().ok_or("в раме нет точек")?;
    let x0 = reference.position.x;
    let y0 = reference.position.y;
    let mut loads = Vec::new();
    let mut load_sum = [0.0; 3];
    let mut reaction_sum = [0.0; 3];
    let moment = |x: f64, y: f64, fx: f64, fy: f64, mz: f64| (x - x0) * fy - (y - y0) * fx + mz;
    let mut add_load = |name: String, x: f64, y: f64, fx: f64, fy: f64, mz: f64| {
        if fx.abs() + fy.abs() + mz.abs() <= 1e-12 {
            return;
        }
        let m = moment(x, y, fx, fy, mz);
        load_sum[0] += fx;
        load_sum[1] += fy;
        load_sum[2] += m;
        loads.push(vec![
            name,
            format_number(fx),
            format_number(fy),
            format_number(m),
        ]);
    };
    for (node, data) in model.nodes.iter().zip(&input.nodes) {
        add_load(
            format!("Точка {}", node.id),
            node.position.x,
            node.position.y,
            data.fx,
            data.fy,
            data.mz,
        );
    }
    for (rod, member) in model.rods.iter().zip(&input.members) {
        let a = model.nodes[rod.start_node].position;
        let b = model.nodes[rod.end_node].position;
        let length = model.rod_length(rod)?;
        add_load(
            format!("Стержень {}, q·L", rod.id),
            (a.x + b.x) / 2.0,
            (a.y + b.y) / 2.0,
            member.qx * length,
            member.qy * length,
            0.0,
        );
        for (index, load) in member.point_loads.iter().enumerate() {
            add_load(
                format!("Стержень {}, сила {}", rod.id, index + 1),
                a.x + (b.x - a.x) * load.xi,
                a.y + (b.y - a.y) * load.xi,
                load.fx,
                load.fy,
                load.mz,
            );
        }
    }
    let mut reactions = Vec::new();
    for ((node, data), value) in model
        .nodes
        .iter()
        .zip(&input.nodes)
        .zip(&fem.actual.reactions)
    {
        if data.support == SupportKind::Free {
            continue;
        }
        let m = moment(
            node.position.x,
            node.position.y,
            value[0],
            value[1],
            value[2],
        );
        for i in 0..3 {
            reaction_sum[i] += [value[0], value[1], m][i];
        }
        reactions.push(vec![
            format!("Опора {}", node.id),
            format_number(value[0]),
            format_number(value[1]),
            format_number(m),
        ]);
    }
    body.push_str(&paragraph(
        &format!("Проверка равновесия всей рамы относительно точки {}. Момент каждого воздействия включает плечо силы и приложенную пару. Глобальные оси: X вправо, Y вверх; положительный Mz против часовой стрелки.", reference.id),
        None, false,
    ));
    body.push_str(&caption("Заданные силы и моменты"));
    body.push_str(&table(
        &["Воздействие", "Fₓ", "Fᵧ", "M относительно опоры"],
        &loads,
    ));
    body.push_str(&caption("Реакции в глобальных осях"));
    body.push_str(&table(
        &["Опора", "Rₓ", "Rᵧ", "M относительно опоры"],
        &reactions,
    ));
    for (axis, i) in [("ΣFₓ", 0), ("ΣFᵧ", 1), ("ΣMᶻ", 2)] {
        let residual = reaction_sum[i] + load_sum[i];
        let residual = if residual.abs() < 1e-8 { 0.0 } else { residual };
        body.push_str(&calculation_paragraph(&format!(
            "{axis} = ({}) + ({}) = {}",
            format_number(reaction_sum[i]),
            format_number(load_sum[i]),
            format_number(residual),
        )));
    }
    if fem.stiffness_mode != StiffnessMode::Determinate {
        body.push_str(&paragraph("Если рама статически неопределима, уравнения равновесия проверяют реакции, найденные МКЭ; для определения всех реакций также требуются условия совместности деформаций.", None, false));
    }
    append_component_static_equations(body, model, input)?;
    Ok(())
}

struct StaticUnknown {
    label: String,
    component: usize,
    other_component: Option<usize>,
    node: usize,
    direction: [f64; 3],
}

/// Составляет уравнения равновесия после разрезания по внутренним шарнирам.
/// Для статически определимой системы они образуют квадратную систему относительно
/// опорных и шарнирных реакций; при лишних связях остаётся проверка всей рамы.
fn append_component_static_equations(
    body: &mut String,
    model: &StructuralModel,
    input: &FemProject,
) -> Result<(), String> {
    let mut component_of = vec![usize::MAX; model.rods.len()];
    let mut component_count = 0;
    for first in 0..model.rods.len() {
        if component_of[first] != usize::MAX {
            continue;
        }
        let mut stack = vec![first];
        component_of[first] = component_count;
        while let Some(index) = stack.pop() {
            let rod = &model.rods[index];
            for node in [rod.start_node, rod.end_node] {
                if model.is_internal_hinge_node(node) {
                    continue;
                }
                for (other, candidate) in model.rods.iter().enumerate() {
                    if component_of[other] == usize::MAX
                        && (candidate.start_node == node || candidate.end_node == node)
                    {
                        component_of[other] = component_count;
                        stack.push(other);
                    }
                }
            }
        }
        component_count += 1;
    }
    if component_count == 0 {
        return Ok(());
    }
    let mut owner = vec![usize::MAX; model.nodes.len()];
    for (index, rod) in model.rods.iter().enumerate() {
        for node in [rod.start_node, rod.end_node] {
            owner[node] = owner[node].min(component_of[index]);
        }
    }
    let reference = model.nodes[0].position;
    let mut known = vec![[0.0; 3]; component_count];
    let mut terms = vec![vec![Vec::<String>::new(); 3]; component_count];
    let mut add_load =
        |component: usize, label: &str, x: f64, y: f64, fx: f64, fy: f64, mz: f64| {
            let contribution = [fx, fy, (x - reference.x) * fy - (y - reference.y) * fx + mz];
            for (axis, value) in contribution.into_iter().enumerate() {
                known[component][axis] += value;
                if value.abs() > 1e-10 {
                    terms[component][axis].push(format!("{label}({})", format_number(value)));
                }
            }
        };
    for (index, node) in model.nodes.iter().enumerate() {
        if owner[index] == usize::MAX {
            continue;
        }
        let load = &input.nodes[index];
        add_load(
            owner[index],
            &format!("P_{}", node.id),
            node.position.x,
            node.position.y,
            load.fx,
            load.fy,
            load.mz,
        );
    }
    for (index, (rod, member)) in model.rods.iter().zip(&input.members).enumerate() {
        let a = model.nodes[rod.start_node].position;
        let b = model.nodes[rod.end_node].position;
        let length = model.rod_length(rod)?;
        add_load(
            component_of[index],
            &format!("q_{}L", rod.id),
            (a.x + b.x) / 2.0,
            (a.y + b.y) / 2.0,
            member.qx * length,
            member.qy * length,
            0.0,
        );
        for point in &member.point_loads {
            add_load(
                component_of[index],
                &format!("P_{}({})", rod.id, format_number(point.xi)),
                a.x + (b.x - a.x) * point.xi,
                a.y + (b.y - a.y) * point.xi,
                point.fx,
                point.fy,
                point.mz,
            );
        }
    }
    let mut unknowns = Vec::<StaticUnknown>::new();
    let mut push_unknown = |node: usize, label: String, direction: [f64; 3]| {
        unknowns.push(StaticUnknown {
            label,
            component: owner[node],
            other_component: None,
            node,
            direction,
        });
    };
    for (index, data) in input.nodes.iter().enumerate() {
        if owner[index] == usize::MAX {
            continue;
        }
        let id = &model.nodes[index].id;
        let normal = data.normal_deg.to_radians();
        match data.support {
            SupportKind::Free => (),
            SupportKind::Fixed => {
                push_unknown(index, format!("R_{}x", id), [1.0, 0.0, 0.0]);
                push_unknown(index, format!("R_{}y", id), [0.0, 1.0, 0.0]);
                push_unknown(index, format!("M_{}", id), [0.0, 0.0, 1.0]);
            }
            SupportKind::Pin => {
                push_unknown(index, format!("R_{}x", id), [1.0, 0.0, 0.0]);
                push_unknown(index, format!("R_{}y", id), [0.0, 1.0, 0.0]);
            }
            SupportKind::Roller | SupportKind::Guided => {
                push_unknown(
                    index,
                    format!("R_{}n", id),
                    [normal.cos(), normal.sin(), 0.0],
                );
                if data.support == SupportKind::Guided {
                    push_unknown(index, format!("M_{}", id), [0.0, 0.0, 1.0]);
                }
            }
        }
    }
    for (node, data) in model.nodes.iter().enumerate() {
        if !model.is_internal_hinge_node(node) {
            continue;
        }
        let mut sides = model
            .rods
            .iter()
            .enumerate()
            .filter(|(_, rod)| rod.start_node == node || rod.end_node == node)
            .map(|(index, _)| component_of[index])
            .collect::<Vec<_>>();
        sides.sort_unstable();
        sides.dedup();
        if sides.len() != 2 {
            body.push_str(&paragraph("Разделение по шарниру невозможно: смежные стержни не образуют две независимые части. Реакции и узловой баланс показаны по результату МКЭ.", None, false));
            return Ok(());
        }
        for (axis, direction) in [([1.0, 0.0, 0.0], "x"), ([0.0, 1.0, 0.0], "y")] {
            unknowns.push(StaticUnknown {
                label: format!("H_{}{direction}", data.id),
                component: sides[0],
                other_component: Some(sides[1]),
                node,
                direction: axis,
            });
        }
    }
    let size = component_count * 3;
    if unknowns.len() != size {
        body.push_str(&paragraph("Число неизвестных реакций и шарнирных усилий не совпадает с числом независимых уравнений равновесия частей. Реакции определены МКЭ; одного расчёта по статике недостаточно.", None, false));
        return Ok(());
    }
    let mut matrix = vec![vec![0.0; size]; size];
    let mut rhs = vec![0.0; size];
    for component in 0..component_count {
        for axis in 0..3 {
            rhs[component * 3 + axis] = -known[component][axis];
        }
    }
    for (column, unknown) in unknowns.iter().enumerate() {
        let p = model.nodes[unknown.node].position;
        let [fx, fy, mz] = unknown.direction;
        let coefficients = [
            fx,
            fy,
            (p.x - reference.x) * fy - (p.y - reference.y) * fx + mz,
        ];
        for axis in 0..3 {
            matrix[unknown.component * 3 + axis][column] += coefficients[axis];
            if let Some(other) = unknown.other_component {
                matrix[other * 3 + axis][column] -= coefficients[axis];
            }
        }
    }
    let Some(solution) = solve_static_system(matrix.clone(), rhs) else {
        body.push_str(&paragraph("Уравнения равновесия частей линейно зависимы. Реакции определены МКЭ; одних уравнений статики недостаточно.", None, false));
        return Ok(());
    };
    body.push_str(&heading(
        if component_count == 1 {
            "Определение реакций по уравнениям статики"
        } else {
            "Разрезание по внутренним шарнирам и уравнения статики частей"
        },
        2,
    ));
    if component_count > 1 {
        body.push_str(&paragraph("В каждом внутреннем шарнире вводятся две неизвестные силы Hₓ и Hᵧ. На соседние части они действуют с противоположными знаками; момент через шарнир не передаётся.", None, false));
    }
    for (component, component_terms) in terms.iter().enumerate() {
        let names = model
            .rods
            .iter()
            .enumerate()
            .filter(|(index, _)| component_of[*index] == component)
            .map(|(_, rod)| rod.id.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        body.push_str(&caption(&format!(
            "Часть {}: стержни {names}",
            component + 1
        )));
        for (axis, name) in ["ΣFₓ", "ΣFᵧ", "ΣMᶻ"].into_iter().enumerate() {
            let row = component * 3 + axis;
            let mut expression = unknowns
                .iter()
                .enumerate()
                .filter(|(index, _)| matrix[row][*index].abs() > 1e-10)
                .map(|(index, variable)| {
                    let coefficient = matrix[row][index];
                    if (coefficient - 1.0).abs() < 1e-10 {
                        variable.label.clone()
                    } else if (coefficient + 1.0).abs() < 1e-10 {
                        format!("−{}", variable.label)
                    } else {
                        format!("{}·{}", format_number(coefficient), variable.label)
                    }
                })
                .collect::<Vec<_>>();
            expression.extend(component_terms[axis].iter().cloned());
            if expression.is_empty() {
                expression.push("0".into());
            }
            body.push_str(&calculation_paragraph(&format!(
                "{name}: {} = 0",
                expression.join(" + ")
            )));
        }
    }
    let rows = unknowns
        .iter()
        .zip(solution)
        .map(|(unknown, value)| vec![unknown.label.clone(), format_number(value)])
        .collect::<Vec<_>>();
    body.push_str(&caption("Решение системы уравнений равновесия"));
    body.push_str(&table(&["Неизвестная", "Значение"], &rows));
    Ok(())
}

fn solve_static_system(mut matrix: Vec<Vec<f64>>, mut rhs: Vec<f64>) -> Option<Vec<f64>> {
    let size = rhs.len();
    for column in 0..size {
        let pivot = (column..size)
            .max_by(|&a, &b| matrix[a][column].abs().total_cmp(&matrix[b][column].abs()))?;
        if matrix[pivot][column].abs() < 1e-10 {
            return None;
        }
        matrix.swap(column, pivot);
        rhs.swap(column, pivot);
        let scale = matrix[column][column];
        for value in matrix[column].iter_mut().skip(column) {
            *value /= scale;
        }
        rhs[column] /= scale;
        let pivot_row = matrix[column].clone();
        for row in 0..size {
            if row == column {
                continue;
            }
            let factor = matrix[row][column];
            for (value, pivot_value) in matrix[row].iter_mut().zip(&pivot_row).skip(column) {
                *value -= factor * pivot_value;
            }
            rhs[row] -= factor * rhs[column];
        }
    }
    Some(rhs)
}

fn fem_image_paragraph(rid: usize, description: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="5943600" cy="3863340"/><wp:docPr id="{rid}" name="Эпюра" descr="{}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{rid}" name="fem.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="5943600" cy="3863340"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#,
        xml_escape(description)
    )
}

fn render_fem_epure_png(
    model: &StructuralModel,
    case: &LoadCaseResult,
    quantity: FemQuantity,
) -> Result<Vec<u8>, String> {
    let mut image = RgbImage::from_pixel(
        REPORT_IMAGE_WIDTH,
        REPORT_IMAGE_HEIGHT,
        Rgb([255, 255, 255]),
    );
    let min_x = model
        .nodes
        .iter()
        .map(|n| n.position.x)
        .fold(f64::INFINITY, f64::min);
    let max_x = model
        .nodes
        .iter()
        .map(|n| n.position.x)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_y = model
        .nodes
        .iter()
        .map(|n| n.position.y)
        .fold(f64::INFINITY, f64::min);
    let max_y = model
        .nodes
        .iter()
        .map(|n| n.position.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let range_x = (max_x - min_x).max(1.0);
    let range_y = (max_y - min_y).max(1.0);
    let scale = ((REPORT_IMAGE_WIDTH as f64 - 300.0) / range_x)
        .min((REPORT_IMAGE_HEIGHT as f64 - 240.0) / range_y);
    let ox = (REPORT_IMAGE_WIDTH as f64 - (max_x - min_x) * scale) / 2.0;
    let oy = (REPORT_IMAGE_HEIGHT as f64 - (max_y - min_y) * scale) / 2.0;
    let point = |x: f64, y: f64| -> (i32, i32) {
        (
            (ox + (x - min_x) * scale).round() as i32,
            (REPORT_IMAGE_HEIGHT as f64 - oy - (y - min_y) * scale).round() as i32,
        )
    };
    let max = case
        .members
        .iter()
        .flat_map(|m| (0..=80).map(move |i| quantity.value(m.at(m.length * i as f64 / 80.0)).abs()))
        .fold(0.0_f64, f64::max);
    let ordinate_scale = if max < 1e-12 { 0.0 } else { 95.0 / max };
    let ink = Rgb([45, 54, 64]);
    let color = quantity.color();
    for (rod, member) in model.rods.iter().zip(&case.members) {
        let reversed = model.local_axis_starts_at_end(rod)?;
        let a = model.nodes[if reversed {
            rod.end_node
        } else {
            rod.start_node
        }]
        .position;
        let b = model.nodes[if reversed {
            rod.start_node
        } else {
            rod.end_node
        }]
        .position;
        let start = point(a.x, a.y);
        let end = point(b.x, b.y);
        draw_line(&mut image, start, end, ink, 3);
        let dx = (end.0 - start.0) as f64;
        let dy = (end.1 - start.1) as f64;
        let length = dx.hypot(dy).max(1.0);
        // M оставляем на принятой стороне растянутого волокна;
        // положительные N/Q откладываем вдоль местной +Y.
        let side = if matches!(quantity, FemQuantity::Moment) {
            1.0
        } else {
            -1.0
        };
        let normal = (side * -dy / length, side * dx / length);
        let ordinate_point = |t: f64, value: f64| -> (i32, i32) {
            (
                (start.0 as f64 + dx * t + normal.0 * value * ordinate_scale).round() as i32,
                (start.1 as f64 + dy * t + normal.1 * value * ordinate_scale).round() as i32,
            )
        };
        let mut samples = (0..=80).map(|i| i as f64 / 80.0).collect::<Vec<_>>();
        for load in &member.point_loads_local {
            samples.push((load.xi - 1e-8).max(0.0));
            samples.push((load.xi + 1e-8).min(1.0));
        }
        samples.sort_by(|a, b| a.total_cmp(b));
        let mut previous = None;
        for t in samples {
            let value = quantity.value(member.at(t * member.length));
            let p = ordinate_point(t, value);
            if let Some(last) = previous {
                draw_line(&mut image, last, p, color, 2);
            }
            previous = Some(p);
        }
        let middle = quantity.value(member.at(member.length / 2.0));
        if middle.abs() > 1e-10 {
            let p = ordinate_point(0.5, middle);
            let label = format!("{middle:.2}");
            let label_at = (
                (f64::from(p.0) + normal.0 * 13.0).round() as i32,
                (f64::from(p.1) + normal.1 * 13.0).round() as i32,
            );
            draw_text(&mut image, &label, label_at, 2, color);
        }
        draw_text_centered(
            &mut image,
            &rod.id,
            ((start.0 + end.0) / 2, (start.1 + end.1) / 2 - 18),
            2,
            ink,
        );
    }
    for (index, node) in model.nodes.iter().enumerate() {
        let p = point(node.position.x, node.position.y);
        draw_filled_circle(&mut image, p, 5, Rgb([255, 255, 255]));
        draw_circle(&mut image, p, 5, ink, 2);
        if model.is_internal_hinge_node(index) {
            draw_filled_circle(&mut image, p, 8, Rgb([255, 255, 255]));
            draw_circle(&mut image, p, 8, ink, 2);
        }
        draw_text(&mut image, &node.id, (p.0 + 9, p.1 + 5), 2, ink);
    }
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(image)
        .write_to(&mut bytes, ImageFormat::Png)
        .map_err(|error| format!("не удалось подготовить эпюру для Word: {error}"))?;
    Ok(bytes.into_inner())
}

fn render_fem_scheme_png(model: &StructuralModel, input: &FemProject) -> Result<Vec<u8>, String> {
    render_fem_scheme_png_with_inactive_members(model, input, &[])
}

fn render_fem_scheme_png_with_inactive_members(
    model: &StructuralModel,
    input: &FemProject,
    inactive_members: &[usize],
) -> Result<Vec<u8>, String> {
    let base = render_scheme_png_with_inactive_members(model, inactive_members)?;
    let mut image = image::load_from_memory(&base)
        .map_err(|error| format!("не удалось открыть изображение схемы: {error}"))?
        .to_rgb8();
    let min_x = model
        .nodes
        .iter()
        .map(|n| n.position.x)
        .fold(f64::INFINITY, f64::min);
    let max_x = model
        .nodes
        .iter()
        .map(|n| n.position.x)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_y = model
        .nodes
        .iter()
        .map(|n| n.position.y)
        .fold(f64::INFINITY, f64::min);
    let max_y = model
        .nodes
        .iter()
        .map(|n| n.position.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let range_x = (max_x - min_x).max(1.0);
    let range_y = (max_y - min_y).max(1.0);
    let scale = ((REPORT_IMAGE_WIDTH as f64 - 260.0) / range_x)
        .min((REPORT_IMAGE_HEIGHT as f64 - 190.0) / range_y);
    let ox = (REPORT_IMAGE_WIDTH as f64 - range_x * scale) / 2.0;
    let oy = (REPORT_IMAGE_HEIGHT as f64 - range_y * scale) / 2.0;
    let ink = Rgb([42, 99, 145]);
    for (index, (node, data)) in model.nodes.iter().zip(&input.nodes).enumerate() {
        let p = (
            (ox + (node.position.x - min_x) * scale).round() as i32,
            (REPORT_IMAGE_HEIGHT as f64 - oy - (node.position.y - min_y) * scale).round() as i32,
        );
        if data.support == SupportKind::Free {
            continue;
        }
        if data.support == SupportKind::Fixed {
            let direction = model
                .rods
                .iter()
                .filter_map(|rod| {
                    let other = if rod.start_node == index {
                        rod.end_node
                    } else if rod.end_node == index {
                        rod.start_node
                    } else {
                        return None;
                    };
                    let neighbor = model.nodes.get(other)?;
                    let q = (
                        ox + (neighbor.position.x - min_x) * scale,
                        REPORT_IMAGE_HEIGHT as f64 - oy - (neighbor.position.y - min_y) * scale,
                    );
                    Some((p.0 as f64 - q.0, p.1 as f64 - q.1))
                })
                .fold((0.0, 0.0), |sum, d| (sum.0 + d.0, sum.1 + d.1));
            let length = direction.0.hypot(direction.1);
            let outward = if length > 1e-9 {
                (direction.0 / length, direction.1 / length)
            } else {
                (-1.0, 0.0)
            };
            let tangent = (-outward.1, outward.0);
            let at = |along: f64, away: f64| -> (i32, i32) {
                (
                    (p.0 as f64 + tangent.0 * along + outward.0 * away).round() as i32,
                    (p.1 as f64 + tangent.1 * along + outward.1 * away).round() as i32,
                )
            };
            draw_line(&mut image, at(-25.0, 11.0), at(25.0, 11.0), ink, 4);
            for y in [-24.0, -12.0, 0.0, 12.0, 24.0] {
                draw_line(&mut image, at(y, 11.0), at(y + 8.0, 23.0), ink, 2);
            }
            continue;
        }
        let a = if data.support == SupportKind::Pin {
            90.0
        } else {
            data.normal_deg
        }
        .to_radians();
        let v = (-a.cos(), a.sin());
        let u = (v.1, -v.0);
        let at = |along: f64, away: f64| -> (i32, i32) {
            (
                (p.0 as f64 + u.0 * along + v.0 * away).round() as i32,
                (p.1 as f64 + u.1 * along + v.1 * away).round() as i32,
            )
        };
        if data.support == SupportKind::Guided {
            draw_line(&mut image, at(-13.0, 9.0), at(13.0, 9.0), ink, 4);
            draw_line(&mut image, at(-13.0, 9.0), at(-13.0, 20.0), ink, 2);
            draw_line(&mut image, at(13.0, 9.0), at(13.0, 20.0), ink, 2);
        } else {
            draw_line(&mut image, at(0.0, 4.0), at(-17.0, 24.0), ink, 3);
            draw_line(&mut image, at(0.0, 4.0), at(17.0, 24.0), ink, 3);
            draw_line(&mut image, at(-17.0, 24.0), at(17.0, 24.0), ink, 3);
            if data.support == SupportKind::Roller {
                for side in [-9.0, 9.0] {
                    draw_circle(&mut image, at(side, 29.0), 4, ink, 2);
                }
            }
        }
        let distance = if data.support == SupportKind::Pin {
            27.0
        } else if data.support == SupportKind::Roller {
            35.0
        } else {
            23.0
        };
        draw_line(&mut image, at(-22.0, distance), at(22.0, distance), ink, 2);
        for s in [-18.0, -9.0, 0.0, 9.0, 18.0] {
            draw_line(
                &mut image,
                at(s, distance),
                at(s - 6.0, distance + 8.0),
                ink,
                1,
            );
        }
    }
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(image)
        .write_to(&mut bytes, ImageFormat::Png)
        .map_err(|error| format!("не удалось подготовить схему МКЭ: {error}"))?;
    Ok(bytes.into_inner())
}

fn render_method_primary_actions_png(
    model: &StructuralModel,
    input: &FemProject,
    actions: &[ReleasedAction],
    inactive_members: &[usize],
    section_cuts: &[crate::force_method::SectionCutResult],
) -> Result<Vec<u8>, String> {
    let base = render_fem_scheme_png_with_inactive_members(model, input, inactive_members)?;
    let mut image = image::load_from_memory(&base)
        .map_err(|error| format!("не удалось открыть основную систему: {error}"))?
        .to_rgb8();
    let min_x = model
        .nodes
        .iter()
        .map(|n| n.position.x)
        .fold(f64::INFINITY, f64::min);
    let max_x = model
        .nodes
        .iter()
        .map(|n| n.position.x)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_y = model
        .nodes
        .iter()
        .map(|n| n.position.y)
        .fold(f64::INFINITY, f64::min);
    let max_y = model
        .nodes
        .iter()
        .map(|n| n.position.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let scale = ((REPORT_IMAGE_WIDTH as f64 - 260.0) / (max_x - min_x).max(1.0))
        .min((REPORT_IMAGE_HEIGHT as f64 - 190.0) / (max_y - min_y).max(1.0));
    let ox = (REPORT_IMAGE_WIDTH as f64 - (max_x - min_x) * scale) / 2.0;
    let oy = (REPORT_IMAGE_HEIGHT as f64 - (max_y - min_y) * scale) / 2.0;
    let colors = [Rgb([27, 105, 163]), Rgb([120, 63, 151]), Rgb([0, 130, 113])];
    for (index, action) in actions.iter().enumerate() {
        let color = colors[index % colors.len()];
        for load in &action.applied {
            let node = model
                .nodes
                .get(load.node)
                .ok_or("узел заменяющего действия не найден")?;
            let mut p = (
                (ox + (node.position.x - min_x) * scale).round() as i32,
                (REPORT_IMAGE_HEIGHT as f64 - oy - (node.position.y - min_y) * scale).round()
                    as i32,
            );
            if let Some((cut, side)) = section_cuts.iter().find_map(|cut| {
                if load.node == cut.left_node {
                    Some((cut, -1.0))
                } else if load.node == cut.right_node {
                    Some((cut, 1.0))
                } else {
                    None
                }
            }) {
                let left = &model.rods[cut.left_rod];
                let start = model.nodes[left.start_node].position;
                let end = model.nodes[left.end_node].position;
                let length = (end.x - start.x).hypot(end.y - start.y);
                if length > 0.0 {
                    p.0 += (side * (end.x - start.x) / length * 14.0).round() as i32;
                    p.1 -= (side * (end.y - start.y) / length * 14.0).round() as i32;
                    draw_circle(&mut image, p, 5, color, 2);
                }
            }
            let label = format!("X{} = 1", index + 1);
            if action.cut_rod.is_some() {
                let force = (load.fx, -load.fy);
                let magnitude = force.0.hypot(force.1);
                if magnitude > 1e-10 {
                    let tail = (
                        (f64::from(p.0) - force.0 / magnitude * 65.0).round() as i32,
                        (f64::from(p.1) - force.1 / magnitude * 65.0).round() as i32,
                    );
                    draw_report_arrow(&mut image, tail, p, color, 3);
                    draw_text(&mut image, &label, (tail.0 + 8, tail.1 - 25), 2, color);
                }
                continue;
            }
            if load.fx.abs() > 1e-10 {
                let sign = load.fx.signum() as i32;
                let y = p.1 + (index as i32 % 3 - 1) * 16;
                draw_report_arrow(&mut image, (p.0 - sign * 65, y), (p.0, y), color, 3);
                draw_text(&mut image, &label, (p.0 - sign * 55 - 16, y - 25), 2, color);
            }
            if load.fy.abs() > 1e-10 {
                let sign = load.fy.signum() as i32;
                let x = p.0 + (index as i32 % 3 - 1) * 16;
                draw_report_arrow(&mut image, (x, p.1 + sign * 65), (x, p.1), color, 3);
                draw_text(&mut image, &label, (x + 12, p.1 + sign * 30), 2, color);
            }
            if load.mz.abs() > 1e-10 {
                draw_report_moment(&mut image, p, load.mz.signum(), color);
                draw_text(&mut image, &label, (p.0 + 34, p.1 - 30), 2, color);
            }
        }
    }
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(image)
        .write_to(&mut bytes, ImageFormat::Png)
        .map_err(|error| format!("не удалось подготовить основную систему: {error}"))?;
    Ok(bytes.into_inner())
}

fn render_unified_scheme_png(
    model: &StructuralModel,
    input: &FemProject,
    actual: &LoadCaseResult,
) -> Result<Vec<u8>, String> {
    render_unified_scheme_png_with_inactive_members(model, input, actual, &[])
}

fn render_unified_scheme_png_with_inactive_members(
    model: &StructuralModel,
    input: &FemProject,
    actual: &LoadCaseResult,
    inactive_members: &[usize],
) -> Result<Vec<u8>, String> {
    let base = render_fem_scheme_png_with_inactive_members(model, input, inactive_members)?;
    let mut image = image::load_from_memory(&base)
        .map_err(|error| format!("не удалось открыть расчётную схему: {error}"))?
        .to_rgb8();
    let min_x = model
        .nodes
        .iter()
        .map(|n| n.position.x)
        .fold(f64::INFINITY, f64::min);
    let max_x = model
        .nodes
        .iter()
        .map(|n| n.position.x)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_y = model
        .nodes
        .iter()
        .map(|n| n.position.y)
        .fold(f64::INFINITY, f64::min);
    let max_y = model
        .nodes
        .iter()
        .map(|n| n.position.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let range_x = (max_x - min_x).max(1.0);
    let range_y = (max_y - min_y).max(1.0);
    let scale = ((REPORT_IMAGE_WIDTH as f64 - 260.0) / range_x)
        .min((REPORT_IMAGE_HEIGHT as f64 - 190.0) / range_y);
    let ox = (REPORT_IMAGE_WIDTH as f64 - (max_x - min_x) * scale) / 2.0;
    let oy = (REPORT_IMAGE_HEIGHT as f64 - (max_y - min_y) * scale) / 2.0;
    let point = |x: f64, y: f64| -> (i32, i32) {
        (
            (ox + (x - min_x) * scale).round() as i32,
            (REPORT_IMAGE_HEIGHT as f64 - oy - (y - min_y) * scale).round() as i32,
        )
    };
    let load_color = Rgb([195, 72, 39]);
    let reaction_color = Rgb([0, 130, 140]);
    let axis_color = Rgb([60, 70, 80]);
    for (node, data) in model.nodes.iter().zip(&input.nodes) {
        let p = point(node.position.x, node.position.y);
        let force = (data.fx, -data.fy);
        let magnitude = force.0.hypot(force.1);
        if !inactive_members.is_empty() && magnitude > 1e-10 {
            let tail = (
                (f64::from(p.0) - force.0 / magnitude * 55.0).round() as i32,
                (f64::from(p.1) - force.1 / magnitude * 55.0).round() as i32,
            );
            draw_report_arrow(&mut image, tail, p, load_color, 3);
            draw_text(
                &mut image,
                &format!("F {:.2}", magnitude),
                (tail.0 + 8, tail.1 - 25),
                2,
                load_color,
            );
        } else {
            if data.fx.abs() > 1e-10 {
                let sign = data.fx.signum() as i32;
                draw_report_arrow(&mut image, (p.0 - sign * 55, p.1), p, load_color, 3);
                draw_text(
                    &mut image,
                    &format!("FX {:.2}", data.fx.abs()),
                    (p.0 - 35, p.1 - 31),
                    2,
                    load_color,
                );
            }
            if data.fy.abs() > 1e-10 {
                let sign = data.fy.signum() as i32;
                draw_report_arrow(&mut image, (p.0, p.1 + sign * 55), p, load_color, 3);
                draw_text(
                    &mut image,
                    &format!("FY {:.2}", data.fy.abs()),
                    (p.0 + 13, p.1 - 28),
                    2,
                    load_color,
                );
            }
        }
        if data.mz.abs() > 1e-10 {
            draw_report_moment(&mut image, p, data.mz.signum(), load_color);
            draw_text(
                &mut image,
                &format!("M {:.2}", data.mz.abs()),
                (p.0 + 42, p.1 + 20),
                2,
                load_color,
            );
        }
    }
    for (rod, member) in model.rods.iter().zip(&input.members) {
        let a = model.nodes[rod.start_node].position;
        let b = model.nodes[rod.end_node].position;
        let p0 = point(a.x, a.y);
        let p1 = point(b.x, b.y);
        let q = (member.qx, -member.qy);
        let q_length = q.0.hypot(q.1);
        if q_length > 1e-10 {
            let direction = (q.0 / q_length, q.1 / q_length);
            for i in 1..=7 {
                let t = f64::from(i) / 8.0;
                let at = (
                    (f64::from(p0.0) + f64::from(p1.0 - p0.0) * t).round() as i32,
                    (f64::from(p0.1) + f64::from(p1.1 - p0.1) * t).round() as i32,
                );
                let tail = (
                    (f64::from(at.0) - direction.0 * 36.0).round() as i32,
                    (f64::from(at.1) - direction.1 * 36.0).round() as i32,
                );
                draw_report_arrow(&mut image, tail, at, load_color, 2);
            }
        }
        for load in &member.point_loads {
            let at = point(a.x + (b.x - a.x) * load.xi, a.y + (b.y - a.y) * load.xi);
            let f = (load.fx, -load.fy);
            let magnitude = f.0.hypot(f.1);
            if magnitude > 1e-10 {
                let tail = (
                    (f64::from(at.0) - f.0 / magnitude * 55.0).round() as i32,
                    (f64::from(at.1) - f.1 / magnitude * 55.0).round() as i32,
                );
                draw_report_arrow(&mut image, tail, at, load_color, 3);
            }
            if load.mz.abs() > 1e-10 {
                draw_report_moment(&mut image, at, load.mz.signum(), load_color);
            }
        }
    }
    for ((node, data), reaction) in model.nodes.iter().zip(&input.nodes).zip(&actual.reactions) {
        if data.support == SupportKind::Free {
            continue;
        }
        let p = point(node.position.x, node.position.y);
        if reaction[0].abs() > 1e-10 {
            let sign = reaction[0].signum() as i32;
            let a = (p.0, p.1 + 48);
            let b = (p.0 + sign * 58, p.1 + 48);
            draw_line(&mut image, p, a, reaction_color, 1);
            draw_report_arrow(&mut image, a, b, reaction_color, 3);
            draw_text(
                &mut image,
                &format!("RX {:.2}", reaction[0].abs()),
                (b.0.min(a.0), b.1 + 9),
                2,
                reaction_color,
            );
        }
        if reaction[1].abs() > 1e-10 {
            let sign = reaction[1].signum() as i32;
            let a = (p.0 + 55, p.1);
            let b = (p.0 + 55, p.1 - sign * 58);
            draw_line(&mut image, p, a, reaction_color, 1);
            draw_report_arrow(&mut image, a, b, reaction_color, 3);
            draw_text(
                &mut image,
                &format!("RY {:.2}", reaction[1].abs()),
                (b.0 + 7, b.1),
                2,
                reaction_color,
            );
        }
        if reaction[2].abs() > 1e-10 {
            let center = (p.0 - 65, p.1 + 15);
            draw_line(&mut image, p, center, reaction_color, 1);
            draw_report_moment(&mut image, center, reaction[2].signum(), reaction_color);
            draw_text(
                &mut image,
                &format!("M {:.2}", reaction[2].abs()),
                (center.0 - 25, center.1 + 38),
                2,
                reaction_color,
            );
        }
    }
    let base = (45, REPORT_IMAGE_HEIGHT as i32 - 60);
    draw_report_arrow(&mut image, base, (base.0 + 65, base.1), axis_color, 3);
    draw_report_arrow(&mut image, base, (base.0, base.1 - 65), axis_color, 3);
    draw_text(&mut image, "X", (base.0 + 70, base.1 - 9), 2, axis_color);
    draw_text(&mut image, "Y", (base.0 - 7, base.1 - 90), 2, axis_color);
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(image)
        .write_to(&mut bytes, ImageFormat::Png)
        .map_err(|error| format!("не удалось подготовить схему с реакциями: {error}"))?;
    Ok(bytes.into_inner())
}

fn draw_unit_load_on_epure(
    model: &StructuralModel,
    input: &FemProject,
    component: UnitComponent,
    bytes: Vec<u8>,
) -> Result<Vec<u8>, String> {
    let mut image = image::load_from_memory(&bytes)
        .map_err(|error| format!("не удалось открыть единичную эпюру: {error}"))?
        .to_rgb8();
    let target = model
        .nodes
        .iter()
        .find(|n| n.id == input.target_node_id)
        .ok_or("искомая точка не найдена")?;
    let min_x = model
        .nodes
        .iter()
        .map(|n| n.position.x)
        .fold(f64::INFINITY, f64::min);
    let max_x = model
        .nodes
        .iter()
        .map(|n| n.position.x)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_y = model
        .nodes
        .iter()
        .map(|n| n.position.y)
        .fold(f64::INFINITY, f64::min);
    let max_y = model
        .nodes
        .iter()
        .map(|n| n.position.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let scale = ((REPORT_IMAGE_WIDTH as f64 - 300.0) / (max_x - min_x).max(1.0))
        .min((REPORT_IMAGE_HEIGHT as f64 - 240.0) / (max_y - min_y).max(1.0));
    let ox = (REPORT_IMAGE_WIDTH as f64 - (max_x - min_x) * scale) / 2.0;
    let oy = (REPORT_IMAGE_HEIGHT as f64 - (max_y - min_y) * scale) / 2.0;
    let p = (
        (ox + (target.position.x - min_x) * scale).round() as i32,
        (REPORT_IMAGE_HEIGHT as f64 - oy - (target.position.y - min_y) * scale).round() as i32,
    );
    let color = Rgb([208, 58, 45]);
    match component {
        UnitComponent::X => {
            draw_report_arrow(&mut image, p, (p.0 + 65, p.1), color, 3);
            draw_text(&mut image, "1 X", (p.0 + 15, p.1 - 26), 2, color);
        }
        UnitComponent::Y => {
            draw_report_arrow(&mut image, (p.0, p.1 + 65), p, color, 3);
            draw_text(&mut image, "1 Y", (p.0 + 15, p.1 + 31), 2, color);
        }
        UnitComponent::Rotation => {
            draw_report_moment(&mut image, p, 1.0, color);
            draw_text(&mut image, "1 M", (p.0 + 40, p.1 + 25), 2, color);
        }
    }
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(image)
        .write_to(&mut output, ImageFormat::Png)
        .map_err(|error| format!("не удалось подготовить единичную систему: {error}"))?;
    Ok(output.into_inner())
}

/// Создаёт готовый DOCX-отчёт в памяти.
#[cfg(test)]
pub fn build_word_report(
    model: &StructuralModel,
    rigidity: Rigidity,
    expansion: ThermalExpansion,
    effects: EffectsSelection,
) -> Result<Vec<u8>, String> {
    build_word_report_with_rounding(model, rigidity, expansion, effects, None)
}

pub fn build_word_report_with_rounding(
    model: &StructuralModel,
    rigidity: Rigidity,
    expansion: ThermalExpansion,
    effects: EffectsSelection,
    decimals: Option<u8>,
) -> Result<Vec<u8>, String> {
    model.validate()?;
    let results = calculate_displacement_components_with_rounding(model, rigidity, decimals)?;
    let thermal =
        calculate_thermal_displacement_components_with_rounding(model, expansion, decimals)?;
    let kinematic = calculate_kinematic_displacement_components_with_rounding(model, Some(5))?;
    let scheme_png = render_scheme_png(model)?;
    let mut document_xml = build_document_xml(
        model,
        rigidity,
        expansion,
        effects,
        DisplacementReportValues {
            force: &results,
            thermal: &thermal,
            kinematic: &kinematic,
        },
        None,
    )?;
    if let Some(decimals) = decimals {
        let note = paragraph(&format!("Учебный режим: силовые и температурные вклады округлены до {decimals} знаков после запятой; кинематические вклады — до пяти. Исходные свойства и коэффициенты сохранены с полной точностью."), None, false);
        document_xml = document_xml.replacen("<w:body>", &format!("<w:body>{note}"), 1);
    }

    let mut archive = StoredZip::default();
    archive.add("[Content_Types].xml", content_types_xml().as_bytes());
    archive.add("_rels/.rels", package_relationships_xml().as_bytes());
    archive.add("docProps/core.xml", core_properties_xml().as_bytes());
    archive.add("docProps/app.xml", app_properties_xml().as_bytes());
    archive.add("word/document.xml", document_xml.as_bytes());
    archive.add(
        "word/_rels/document.xml.rels",
        document_relationships_xml().as_bytes(),
    );
    archive.add("word/styles.xml", styles_xml().as_bytes());
    archive.add("word/media/frame.png", &scheme_png);
    archive.finish()
}

/// Общий отчёт по рассчитанной системе МКЭ и всем выбранным воздействиям.
/// Передача эпюр выполняется на копии модели: экспорт не меняет проект.
pub fn build_unified_word_report_with_rounding(
    model: &StructuralModel,
    input: &FemProject,
    fem: &FemResult,
    rigidity: Rigidity,
    expansion: ThermalExpansion,
    effects: EffectsSelection,
    decimals: Option<u8>,
) -> Result<Vec<u8>, String> {
    build_unified_word_report_with_force_method(
        model, input, fem, None, rigidity, expansion, effects, decimals,
    )
}

/// Общий отчёт с разделом метода сил, когда расчёт основной системы выполнен.
#[allow(clippy::too_many_arguments)]
pub fn build_unified_word_report_with_force_method(
    model: &StructuralModel,
    input: &FemProject,
    fem: &FemResult,
    force_method: Option<&ForceMethodResult>,
    rigidity: Rigidity,
    expansion: ThermalExpansion,
    effects: EffectsSelection,
    decimals: Option<u8>,
) -> Result<Vec<u8>, String> {
    build_unified_word_report_with_force_method_and_diagrams(
        model,
        input,
        fem,
        force_method,
        rigidity,
        expansion,
        effects,
        decimals,
        &[],
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_unified_word_report_with_force_method_and_diagrams(
    model: &StructuralModel,
    input: &FemProject,
    fem: &FemResult,
    force_method: Option<&ForceMethodResult>,
    rigidity: Rigidity,
    expansion: ThermalExpansion,
    effects: EffectsSelection,
    decimals: Option<u8>,
    diagrams: &[ForceReportDiagram],
) -> Result<Vec<u8>, String> {
    model.validate()?;
    if !input.is_aligned(model) {
        return Err("геометрия МКЭ не совпадает с текущей рамой".into());
    }
    let displacement_model = fem.apply_to_model_with_rounding(model, input, decimals)?;
    let force =
        calculate_displacement_components_with_rounding(&displacement_model, rigidity, decimals)?;
    let thermal = calculate_thermal_displacement_components_with_rounding(
        &displacement_model,
        expansion,
        decimals,
    )?;
    let kinematic =
        calculate_kinematic_displacement_components_with_rounding(&displacement_model, Some(5))?;
    let mut images = vec![(
        "frame.png".to_string(),
        render_unified_scheme_png(&displacement_model, input, &fem.actual)?,
    )];
    let mut fem_body = String::new();
    append_unified_fem_sections(
        &mut fem_body,
        &mut images,
        &displacement_model,
        input,
        fem,
        effects,
    )?;
    if let Some(result) = force_method {
        append_force_method_sections(
            &mut fem_body,
            &mut images,
            model,
            input,
            result,
            false,
            diagrams,
        )?;
    }
    let mut document_xml = build_document_xml(
        &displacement_model,
        rigidity,
        expansion,
        effects,
        DisplacementReportValues {
            force: &force,
            thermal: &thermal,
            kinematic: &kinematic,
        },
        Some(&fem_body),
    )?;
    if let Some(decimals) = decimals {
        let note = paragraph(&format!("Учебный режим: силовые и температурные вклады округлены до {decimals} знаков после запятой; кинематические вклады — до пяти. Исходные свойства и коэффициенты сохранены с полной точностью."), None, false);
        document_xml = document_xml.replacen("<w:body>", &format!("<w:body>{note}"), 1);
    }
    let mut relationships = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
    );
    for (index, (name, _)) in images.iter().enumerate() {
        relationships.push_str(&format!(r#"<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/{}"/>"#, index + 2, name));
    }
    relationships.push_str("</Relationships>");
    let mut archive = StoredZip::default();
    archive.add("[Content_Types].xml", content_types_xml().as_bytes());
    archive.add("_rels/.rels", package_relationships_xml().as_bytes());
    archive.add("docProps/core.xml", core_properties_xml().as_bytes());
    archive.add("docProps/app.xml", app_properties_xml().as_bytes());
    archive.add("word/document.xml", document_xml.as_bytes());
    archive.add("word/_rels/document.xml.rels", relationships.as_bytes());
    archive.add("word/styles.xml", styles_xml().as_bytes());
    for (name, image) in images {
        archive.add(&format!("word/media/{name}"), &image);
    }
    archive.finish()
}

struct DisplacementReportValues<'a> {
    force: &'a DisplacementComponents,
    thermal: &'a ThermalDisplacementComponents,
    kinematic: &'a KinematicDisplacementComponents,
}

fn build_document_xml(
    model: &StructuralModel,
    rigidity: Rigidity,
    expansion: ThermalExpansion,
    effects: EffectsSelection,
    values: DisplacementReportValues<'_>,
    fem_body: Option<&str>,
) -> Result<String, String> {
    let DisplacementReportValues {
        force,
        thermal,
        kinematic,
    } = values;
    let has_unit = |select: fn(&crate::Rod) -> &Diagram| {
        model
            .rods
            .iter()
            .any(|rod| *select(rod) != Diagram::default())
    };
    let has_load = model.rods.iter().any(|rod| {
        rod.load_diagram != Diagram::default()
            || rod.normal_diagram != Diagram::default()
            || rod.shear_diagram != Diagram::default()
    });
    let has_temperature = model.rods.iter().any(|rod| rod.temperature.is_some());
    let has_support_motion = model
        .supports
        .iter()
        .any(|support| support.displacement.abs() > 1e-12);
    let selected = [
        EffectsSelection {
            force: effects.force
                && has_load
                && (has_unit(|r| &r.unit_x_diagram) || has_unit(|r| &r.unit_normal_x_diagram)),
            thermal: effects.thermal
                && has_temperature
                && (has_unit(|r| &r.unit_x_diagram) || has_unit(|r| &r.unit_normal_x_diagram)),
            kinematic: effects.kinematic
                && has_support_motion
                && model
                    .supports
                    .iter()
                    .any(|s| s.unit_x_reaction.abs() > 1e-12),
        },
        EffectsSelection {
            force: effects.force
                && has_load
                && (has_unit(|r| &r.unit_y_diagram) || has_unit(|r| &r.unit_normal_y_diagram)),
            thermal: effects.thermal
                && has_temperature
                && (has_unit(|r| &r.unit_y_diagram) || has_unit(|r| &r.unit_normal_y_diagram)),
            kinematic: effects.kinematic
                && has_support_motion
                && model
                    .supports
                    .iter()
                    .any(|s| s.unit_y_reaction.abs() > 1e-12),
        },
        EffectsSelection {
            force: effects.force
                && has_load
                && (has_unit(|r| &r.unit_rotation_diagram)
                    || has_unit(|r| &r.unit_normal_rotation_diagram)),
            thermal: effects.thermal
                && has_temperature
                && (has_unit(|r| &r.unit_rotation_diagram)
                    || has_unit(|r| &r.unit_normal_rotation_diagram)),
            kinematic: effects.kinematic
                && has_support_motion
                && model
                    .supports
                    .iter()
                    .any(|s| s.unit_rotation_reaction.abs() > 1e-12),
        },
    ];
    let available = |i: usize| selected[i].force || selected[i].thermal || selected[i].kinematic;
    let force_present = selected.iter().any(|s| s.force);
    let thermal_present = selected.iter().any(|s| s.thermal);
    let kinematic_present = selected.iter().any(|s| s.kinematic);
    let horizontal = &force.horizontal;
    let vertical = &force.vertical;
    let rotation = &force.rotation;
    let target = &model.nodes[model.target_node].id;
    let mut body = String::new();

    body.push_str(&paragraph(
        if available(2) {
            "Расчёт перемещений и поворота точки плоской стержневой рамы"
        } else {
            "Расчёт перемещений точки плоской стержневой рамы"
        },
        Some("Title"),
        true,
    ));
    let included_effects = [
        force_present.then_some("силового"),
        thermal_present.then_some("температурного"),
        kinematic_present.then_some("кинематического"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    let report_scope = if included_effects.is_empty() {
        "только исходные данные".to_string()
    } else {
        format!("расчёт {} воздействия", included_effects.join(" и "))
    };
    let mut totals = Vec::new();
    for (index, symbol, force, temp, kin) in [
        (
            0,
            "Δx",
            horizontal,
            &thermal.horizontal,
            kinematic.horizontal.total,
        ),
        (
            1,
            "Δy",
            vertical,
            &thermal.vertical,
            kinematic.vertical.total,
        ),
        (
            2,
            "φ",
            rotation,
            &thermal.rotation,
            kinematic.rotation.total,
        ),
    ] {
        if available(index) {
            totals.push(format!(
                "{symbol} = {}",
                combined_value(force, temp, kin, selected[index])
            ));
        }
    }
    body.push_str(&paragraph(
        &format!(
            "Отчёт содержит {report_scope} для точки {target}. Итоговые значения: {}.",
            if totals.is_empty() {
                "нет заданных расчётов".into()
            } else {
                totals.join("; ")
            }
        ),
        None,
        false,
    ));

    body.push_str(&heading("Исходные данные", 1));
    if force_present {
        let description = if model.rods.iter().any(|rod| {
            rod.stiffness_preset_id.is_some_and(|id| {
                model
                    .stiffness_presets
                    .iter()
                    .any(|preset| preset.id == id && preset.all_analytical)
            })
        }) {
            "Аналитические наборы задают E = kₑ·E₀, A = kₐ·A₀, I = kᵢ·I₀. Изгибная жёсткость EI = kₑkᵢ·E₀I₀; продольная EA = kₑkₐ·E₀A₀. Для статически неопределимого расчёта МКЭ нужны численные жёсткости.".to_string()
        } else if model
            .rods
            .iter()
            .any(|rod| rod.stiffness_preset_id.is_some())
        {
            "Численные наборы E/A/I задают EA = E·A. Для МКЭ E вводится в кН/см², A в см², I в см⁴; расчётное EI = E·I·10⁻⁴ кН·м². Метод сил сохраняет прежнюю нормировку EI = E·I. Старые аналитические E с численными A/I читаются без изменения.".to_string()
        } else if model
            .rods
            .iter()
            .any(|rod| rod.rigidity_preset_id.is_some())
        {
            "Жёсткости заданы независимо в таблице EI. Без отметки «Задано численно» строка содержит коэффициент перед EI; с отметкой — полное числовое значение.".to_string()
        } else {
            format!(
                "Базовая изгибная жёсткость: {}. Жёсткость участка равна k·EI.",
                rigidity_text(rigidity)
            )
        };
        body.push_str(&paragraph(&description, None, false));
    }
    if thermal_present {
        let description = if model.rods.iter().any(|rod| rod.thermal_preset_id.is_some()) {
            "Коэффициенты температурного расширения заданы независимо в таблице α. Без отметки «Задано численно» строка содержит коэффициент перед α; с отметкой — полное числовое значение. Для каждого стержня: αᵢ·[sₜ·t′/h·∫m ds + t₀·∫n ds], где t′ = |t₁−t₂|.".to_string()
        } else {
            format!("Базовый коэффициент температурного расширения: {}. Для стержня αᵢ = kα·α; t′ = |t₁−t₂|.", expansion_text(expansion))
        };
        body.push_str(&paragraph(&description, None, false));
    }

    let node_rows = model
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            vec![
                (index + 1).to_string(),
                node.id.clone(),
                format_number(node.position.x),
                format_number(node.position.y),
                if index == model.target_node {
                    "искомая точка".into()
                } else {
                    String::new()
                },
            ]
        })
        .collect::<Vec<_>>();
    body.push_str(&caption("Таблица 1  Координаты точек"));
    body.push_str(&table(&["№", "Точка", "x", "y", "Назначение"], &node_rows));

    let mut rod_rows = Vec::with_capacity(model.rods.len());
    let mut diagram_rows = Vec::with_capacity(model.rods.len());
    for rod in &model.rods {
        let start = &model.nodes[rod.start_node].id;
        let end = &model.nodes[rod.end_node].id;
        let reverse = model.local_axis_starts_at_end(rod)?;
        let (axis_start, axis_end) = if reverse { (end, start) } else { (start, end) };
        let length = model.rod_length(rod)?;
        let temperature = rod.temperature.unwrap_or_default();
        let mut row = vec![
            rod.id.clone(),
            format!("{start}–{end}; x: {axis_start}→{axis_end}"),
            format_number(length),
        ];
        if force_present {
            row.push(model.rigidity_value(rod, rigidity)?.formatted("EI"));
        }
        if thermal_present {
            row.extend([
                format_number(rod.section_height),
                model.thermal_value(rod, expansion)?.formatted("α"),
                if rod.temperature.is_some() {
                    format!(
                        "{}; {}",
                        format_number(temperature.upper_or_left),
                        format_number(temperature.lower_or_right)
                    )
                } else {
                    "нет".into()
                },
            ]);
        }
        rod_rows.push(row);
        diagram_rows.push(vec![
            rod.id.clone(),
            diagram_values(&rod.load_diagram, length, reverse, true),
            diagram_values(&rod.normal_diagram, length, reverse, false),
            diagram_values(&rod.shear_diagram, length, reverse, false),
        ]);
    }
    body.push_str(&caption("Таблица 2  Геометрия и параметры стержней"));
    let mut rod_headers = vec!["Стержень", "Узлы", "L"];
    if force_present {
        rod_headers.push("EI стержня");
    }
    if thermal_present {
        rod_headers.extend(["h", "α стержня", "t₁; t₂"]);
    }
    body.push_str(&table(&rod_headers, &rod_rows));
    body.push_str(&caption("Таблица 3  Заданные эпюры M, N и Q"));
    body.push_str(&table(
        &["Стержень", "M  0; L/2; L", "N  0; L/2; L", "Q  0; L/2; L"],
        &diagram_rows,
    ));

    body.push_str(page_break());
    body.push_str(&heading("Расчётная схема", 1));
    body.push_str(&keep_next_paragraph(
        "Размерные линии выполнены засечками. Жёлтым кольцом отмечена точка, перемещение которой определяется.",
    ));
    body.push_str(image_paragraph());
    body.push_str(&caption("Рисунок 1  Геометрия рамы и размеры стержней"));
    if let Some(fem_body) = fem_body {
        body.push_str(fem_body);
    }

    if force_present {
        body.push_str(&heading(
            if selected[2].force {
                "Расчёт силовых перемещений и поворота"
            } else {
                "Расчёт силовых перемещений"
            },
            1,
        ));
        body.push_str(&paragraph(
            if effects.force {
                "Силовое воздействие включено в итог."
            } else {
                "Силовое воздействие рассчитано, но не включено в итог."
            },
            None,
            false,
        ));
        body.push_str(&math_paragraph("Δ = Σ ∫ Mₚ m₁ / (EIᵢ) dx"));
        body.push_str(empty_paragraph());
        body.push_str(&paragraph(
        "На линейных и постоянных участках применяется аналитическое перемножение трапеций. Если хотя бы одна эпюра параболическая, используется трёхточечная формула Симпсона. Вклад каждого стержня делится на его EI.",
        None,
        false,
    ));

        if selected[0].force {
            append_component(
                &mut body,
                model,
                "Горизонтальное перемещение",
                "Δx",
                horizontal,
                4,
            );
        }
        if selected[1].force {
            append_component(
                &mut body,
                model,
                "Вертикальное перемещение",
                "Δy",
                vertical,
                5,
            );
        }
        if selected[2].force {
            append_component(&mut body, model, "Поворот точки", "φ", rotation, 6);
        }
    }

    if thermal_present {
        body.push_str(page_break());
        body.push_str(&heading("Расчёт температурных перемещений", 1));
        body.push_str(&math_paragraph(
            "ΔT = Σ αᵢ·[sₜ·t′·∫m ds/h + t₀·∫n ds],  t′=|t₁−t₂|",
        ));
        body.push_str(&paragraph(
        if effects.thermal {
            "Температурное воздействие включено в итог. t′ всегда берётся по модулю; знак изгиба определяется стороной наиболее нагретых волокон."
        } else {
            "Температурное воздействие рассчитано, но не включено в итог. t′ всегда берётся по модулю; знак изгиба определяется стороной наиболее нагретых волокон."
        },
        None,
        false,
    ));
        if selected[0].thermal {
            append_thermal_component(
                &mut body,
                "Горизонтальное температурное перемещение",
                "Δx(T)",
                &thermal.horizontal,
                7,
            );
        }
        if selected[1].thermal {
            append_thermal_component(
                &mut body,
                "Вертикальное температурное перемещение",
                "Δy(T)",
                &thermal.vertical,
                8,
            );
        }
        if selected[2].thermal {
            append_thermal_component(
                &mut body,
                "Температурный поворот точки",
                "φ(T)",
                &thermal.rotation,
                9,
            );
        }
    }

    if kinematic_present {
        body.push_str(page_break());
        body.push_str(&heading("Расчёт кинематических перемещений", 1));
        body.push_str(&math_paragraph("ΔK = −Σ Rᵢ⁽¹⁾·cᵢ"));
        body.push_str(&paragraph("Положительные X и Y направлены вправо и вверх; положительный поворот — против часовой стрелки. Реакции заданы для соответствующих единичных систем.", None, false));
        if selected[0].kinematic {
            append_kinematic_component(
                &mut body,
                "Горизонтальное перемещение",
                "Δx(K)",
                &kinematic.horizontal,
                10,
            );
        }
        if selected[1].kinematic {
            append_kinematic_component(
                &mut body,
                "Вертикальное перемещение",
                "Δy(K)",
                &kinematic.vertical,
                11,
            );
        }
        if selected[2].kinematic {
            append_kinematic_component(&mut body, "Поворот точки", "φ(K)", &kinematic.rotation, 12);
        }
    }

    if available(0) || available(1) || available(2) {
        body.push_str(&heading("Итог", 1));
        let headings = ["Δx", "Δy", "φ"];
        let forces = [horizontal, vertical, rotation];
        let temperatures = [&thermal.horizontal, &thermal.vertical, &thermal.rotation];
        let kinematics = [
            kinematic.horizontal.total,
            kinematic.vertical.total,
            kinematic.rotation.total,
        ];
        let mut headers = vec!["Воздействие"];
        for (i, heading) in headings.iter().enumerate() {
            if available(i) {
                headers.push(*heading);
            }
        }
        let mut rows = Vec::new();
        for (name, active) in [
            ("Силовое", force_present),
            ("Температурное", thermal_present),
            ("Кинематическое", kinematic_present),
        ] {
            if !active {
                continue;
            }
            let mut row = vec![name.to_string()];
            for i in 0..3 {
                if !available(i) {
                    continue;
                }
                let value = match name {
                    "Силовое" if selected[i].force => displacement_views(forces[i]),
                    "Температурное" if selected[i].thermal => {
                        temperatures[i].formatted_displacement()
                    }
                    "Кинематическое" if selected[i].kinematic => {
                        format_number(kinematics[i])
                    }
                    _ => "—".into(),
                };
                row.push(value);
            }
            rows.push(row);
        }
        let mut total_row = vec!["ИТОГО".to_string()];
        for i in 0..3 {
            if available(i) {
                total_row.push(combined_value(
                    forces[i],
                    temperatures[i],
                    kinematics[i],
                    selected[i],
                ));
            }
        }
        rows.push(total_row);
        body.push_str(&table(&headers, &rows));
        body.push_str(&final_result_paragraph(&format!(
            "Точка {target}: {}",
            totals.join("; ")
        )));
        body.push_str(&paragraph(if available(2) { "Знаки Δx и Δy соответствуют направлениям глобальных осей X и Y. Положительный поворот φ направлен против часовой стрелки." } else { "Знаки Δx и Δy соответствуют направлениям глобальных осей X и Y." }, None, false));
    }

    body.push_str(
        r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1008" w:right="1008" w:bottom="1008" w:left="1008" w:header="500" w:footer="500" w:gutter="0"/></w:sectPr>"#,
    );

    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body>{body}</w:body></w:document>"#
    ))
}

fn append_component(
    body: &mut String,
    model: &StructuralModel,
    title: &str,
    symbol: &str,
    result: &CalculationResult,
    table_number: usize,
) {
    body.push_str(&heading(title, 2));
    let rows = result
        .contributions
        .iter()
        .map(|item| {
            vec![
                item.segment_id.clone(),
                item.method.to_string(),
                triple(item.load_values),
                triple(item.unit_values),
                format_number(item.raw_integral),
                item.property.map_or_else(
                    || format!("{} · EI", format_number(item.rigidity_factor)),
                    |value| value.formatted("EI"),
                ),
                force_contribution_text(item),
            ]
        })
        .collect::<Vec<_>>();
    body.push_str(&caption(&format!(
        "Таблица {table_number}  Вклады стержней в {symbol}"
    )));
    body.push_str(&table(
        &[
            "Стержень",
            "Метод",
            "Mₚ  L; L/2; R",
            "m₁  L; L/2; R",
            "Интеграл",
            "EI стержня",
            "Вклад",
        ],
        &rows,
    ));
    body.push_str(&keep_next_paragraph(
        "Подробная подстановка по каждому стержню, включая нулевые слагаемые:",
    ));
    for (index, item) in result.contributions.iter().enumerate() {
        let length = model
            .rods
            .get(index)
            .and_then(|rod| model.rod_length(rod).ok())
            .unwrap_or(0.0);
        body.push_str(&calculation_paragraph(&format!(
            "Стержень {}. {}",
            item.segment_id,
            integration_formula(item.method)
        )));
        body.push_str(&calculation_paragraph(&format!(
            "Подстановка: I = {} = {}; I/EIᵢ = {} / {} = {}",
            substituted_integral(length, item),
            format_number(item.raw_integral),
            format_number(item.raw_integral),
            item.property.map_or_else(
                || format!("{} · EI", format_number(item.rigidity_factor)),
                |value| value.formatted("EI")
            ),
            force_contribution_text(item)
        )));
    }
    let sum = result
        .contributions
        .iter()
        .map(force_contribution_text)
        .collect::<Vec<_>>()
        .join(" + ");
    let sum = if sum.is_empty() { "0" } else { &sum };
    body.push_str(&calculation_paragraph(&format!(
        "Сумма без сокращений: Σ(∫Mₚ·m₁ dx / EIᵢ) = {sum} = {}",
        result.formatted_displacement()
    )));
    body.push_str(empty_paragraph());
    body.push_str(&result_paragraph(&format!(
        "{symbol} = {}",
        displacement_views(result)
    )));
}

fn append_thermal_component(
    body: &mut String,
    title: &str,
    symbol: &str,
    result: &ThermalCalculationResult,
    table_number: usize,
) {
    body.push_str(&heading(title, 2));
    let rows = result
        .contributions
        .iter()
        .map(|item| {
            vec![
                item.rod_id.clone(),
                if item.active {
                    "да".into()
                } else {
                    "нет".into()
                },
                format_number(item.section_height),
                item.property.map_or_else(
                    || format!("{} · α", format_number(item.expansion_factor)),
                    |value| value.formatted("α"),
                ),
                format!(
                    "{}; {}",
                    format_number(item.upper_or_left),
                    format_number(item.lower_or_right)
                ),
                format!(
                    "{}; {}",
                    format_number(item.temperature_difference),
                    format_number(item.mean_temperature)
                ),
                format_number(item.bending_term),
                format_number(item.axial_term),
                thermal_contribution_text(item),
            ]
        })
        .collect::<Vec<_>>();
    body.push_str(&caption(&format!(
        "Таблица {table_number}  Температурные вклады стержней в {symbol}"
    )));
    body.push_str(&table(
        &[
            "Стержень",
            "T",
            "h",
            "α стержня",
            "t₁; t₂",
            "t′; t₀",
            "Изгиб",
            "Ось",
            "Сумма",
        ],
        &rows,
    ));
    body.push_str(&keep_next_paragraph(
        "Подробная подстановка по каждому стержню, включая нулевые слагаемые:",
    ));
    for item in &result.contributions {
        body.push_str(&calculation_paragraph(&format!(
            "Стержень {}: t′=|{}−{}|={}; наиболее нагретая сторона={}; sₜ={}; t₀=({}+{})/2={}",
            item.rod_id,
            format_number(item.upper_or_left),
            format_number(item.lower_or_right),
            format_number(item.temperature_difference),
            hotter_side_text(item.hotter_side),
            format_number(item.hotter_side_sign),
            format_number(item.upper_or_left),
            format_number(item.lower_or_right),
            format_number(item.mean_temperature),
        )));
        body.push_str(&calculation_paragraph(&format!(
            "{}·[{}·{}/{}·{} + {}·{}] = {}·[{} + {}] = {}{}",
            item.property.map_or_else(
                || format!("{} · α", format_number(item.expansion_factor)),
                |value| value.formatted("α")
            ),
            format_number(item.hotter_side_sign),
            format_number(item.temperature_difference),
            format_number(item.section_height),
            format_number(item.unit_moment_area),
            format_number(item.mean_temperature),
            format_number(item.unit_normal_area),
            item.property.map_or_else(
                || format!("{} · α", format_number(item.expansion_factor)),
                |value| value.formatted("α")
            ),
            format_number(item.bending_term),
            format_number(item.axial_term),
            thermal_contribution_text(item),
            if item.active {
                ""
            } else {
                " (температурное воздействие выключено)"
            },
        )));
    }
    let sum = result
        .contributions
        .iter()
        .map(thermal_contribution_text)
        .collect::<Vec<_>>()
        .join(" + ");
    body.push_str(&calculation_paragraph(&format!(
        "Сумма: {sum} = {}",
        result.formatted_displacement()
    )));
    body.push_str(&result_paragraph(&format!(
        "{symbol} = {}",
        result.formatted_displacement()
    )));
}

fn append_kinematic_component(
    body: &mut String,
    title: &str,
    symbol: &str,
    result: &KinematicResult,
    table_number: usize,
) {
    body.push_str(&heading(title, 2));
    let rows = result
        .contributions
        .iter()
        .map(|item| {
            vec![
                item.node_id.clone(),
                if item.direction == SupportDirection::Normal {
                    format!("N ({}°)", format_number(item.normal_deg))
                } else {
                    item.direction.symbol().into()
                },
                format_number(item.displacement),
                format_number(item.unit_reaction),
                format!("{:.5}", item.value),
            ]
        })
        .collect::<Vec<_>>();
    body.push_str(&caption(&format!(
        "Таблица {table_number}  Опорные связи для {symbol}"
    )));
    body.push_str(&table(
        &["Точка", "Направление", "cᵢ", "Rᵢ⁽¹⁾", "−Rᵢ⁽¹⁾·cᵢ"],
        &rows,
    ));
    body.push_str(&keep_next_paragraph(
        "Подстановка по всем опорным связям, включая нулевые слагаемые:",
    ));
    for item in &result.contributions {
        body.push_str(&calculation_paragraph(&format!(
            "{} {}: −({})·({}) = {:.5}",
            item.node_id,
            item.direction.symbol(),
            format_number(item.unit_reaction),
            format_number(item.displacement),
            item.value
        )));
    }
    let sum = result
        .contributions
        .iter()
        .map(|item| format!("{:.5}", item.value))
        .collect::<Vec<_>>()
        .join(" + ");
    let sum = if sum.is_empty() { "0" } else { &sum };
    body.push_str(&calculation_paragraph(&format!(
        "{symbol} = {sum} = {:.5}",
        result.total
    )));
    body.push_str(&result_paragraph(&format!(
        "{symbol} = {:.5}",
        result.total
    )));
}

fn combined_value(
    force: &CalculationResult,
    thermal: &ThermalCalculationResult,
    kinematic: f64,
    effects: EffectsSelection,
) -> String {
    let force_numeric = effects
        .force
        .then(|| force.numeric_displacement())
        .flatten();
    let thermal_numeric = effects
        .thermal
        .then(|| thermal.numeric_displacement())
        .flatten();
    let all_selected_numeric = (!effects.force || force_numeric.is_some())
        && (!effects.thermal || thermal_numeric.is_some());
    if all_selected_numeric {
        return format_number(
            force_numeric.unwrap_or(0.0)
                + thermal_numeric.unwrap_or(0.0)
                + if effects.kinematic { kinematic } else { 0.0 },
        );
    }
    let mut terms = Vec::new();
    if effects.force && force_numeric.is_none() && force.numerator.abs() > 1.0e-12 {
        terms.push(force.formatted_symbolic_part());
    }
    if effects.thermal && thermal_numeric.is_none() && thermal.coefficient.abs() > 1.0e-12 {
        terms.push(format!("α · {}", format_number(thermal.coefficient)));
    }
    let numeric = if effects.force {
        force_numeric.unwrap_or(force.numeric_part)
    } else {
        0.0
    } + if effects.thermal {
        thermal_numeric.unwrap_or(thermal.numeric_part)
    } else {
        0.0
    } + if effects.kinematic { kinematic } else { 0.0 };
    if numeric.abs() > 1.0e-12 {
        terms.push(format_number(numeric));
    }
    if terms.is_empty() {
        "0".into()
    } else {
        terms.join(" + ").replace(" + -", " - ")
    }
}

fn integration_formula(method: IntegrationMethod) -> &'static str {
    match method {
        IntegrationMethod::TrapezoidalProduct => "I = L/6 · [Mₚ,L·(2·mL + mR) + Mₚ,R·(mL + 2·mR)]",
        IntegrationMethod::SimpsonThreePoint => "I = L/6 · [Mₚ,L·mL + 4·Mₚ,m·mm + Mₚ,R·mR]",
    }
}

fn substituted_integral(length: f64, item: &crate::SegmentContribution) -> String {
    let load = item.load_values.map(format_number);
    let unit = item.unit_values.map(format_number);
    match item.method {
        IntegrationMethod::TrapezoidalProduct => format!(
            "{}/6 · [{}·(2·{} + {}) + {}·({} + 2·{})]",
            format_number(length),
            load[0],
            unit[0],
            unit[2],
            load[2],
            unit[0],
            unit[2]
        ),
        IntegrationMethod::SimpsonThreePoint => format!(
            "{}/6 · [{}·{} + 4·{}·{} + {}·{}]",
            format_number(length),
            load[0],
            unit[0],
            load[1],
            unit[1],
            load[2],
            unit[2]
        ),
    }
}

fn force_contribution_text(item: &crate::SegmentContribution) -> String {
    match item.property {
        Some(value) if value.numeric => format_number(item.integral),
        _ => format!("{} / EI", format_number(item.integral)),
    }
}

fn thermal_contribution_text(item: &crate::ThermalRodContribution) -> String {
    match item.property {
        Some(value) if value.numeric => format_number(item.coefficient),
        _ => format!("α · {}", format_number(item.coefficient)),
    }
}

fn displacement_views(result: &CalculationResult) -> String {
    let fraction = result.formatted_displacement();
    let decimal = result.formatted_decimal_displacement();
    if fraction == decimal {
        fraction
    } else {
        format!("{fraction} ≈ {decimal}")
    }
}

fn rigidity_text(rigidity: Rigidity) -> String {
    match rigidity {
        Rigidity::Symbolic => "аналитическая константа EI".into(),
        Rigidity::Numeric(value) => format!("EI = {}", format_number(value)),
    }
}

fn expansion_text(expansion: ThermalExpansion) -> String {
    match expansion {
        ThermalExpansion::Symbolic => "аналитическая константа α".into(),
        ThermalExpansion::Numeric(value) => {
            format!("α = {} 1/°C", format_number(value))
        }
    }
}

fn hotter_side_text(side: Option<FiberSide>) -> &'static str {
    match side {
        Some(FiberSide::UpperOrLeft) => "верх/лево",
        Some(FiberSide::LowerOrRight) => "низ/право",
        Some(FiberSide::OnAxis) | None => "нет (t₁=t₂)",
    }
}

fn diagram_values(diagram: &Diagram, length: f64, reverse: bool, moment: bool) -> String {
    let sign = if reverse && moment { -1.0 } else { 1.0 };
    format!(
        "{}; {}; {}",
        format_number(sign * diagram.value_at(length, if reverse { 1.0 } else { 0.0 })),
        format_number(sign * diagram.midpoint_value(length)),
        format_number(sign * diagram.value_at(length, if reverse { 0.0 } else { 1.0 }))
    )
}

fn triple(values: [f64; 3]) -> String {
    format!(
        "{}; {}; {}",
        format_number(values[0]),
        format_number(values[1]),
        format_number(values[2])
    )
}

fn paragraph(text: &str, style: Option<&str>, centered: bool) -> String {
    let style_xml = style.map_or(String::new(), |value| {
        format!(r#"<w:pStyle w:val="{}"/>"#, xml_escape(value))
    });
    let align = if centered {
        r#"<w:jc w:val="center"/>"#
    } else {
        ""
    };
    format!(
        r#"<w:p><w:pPr>{style_xml}{align}<w:spacing w:after="120"/></w:pPr><w:r><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
        xml_escape(text)
    )
}

fn keep_next_paragraph(text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:keepNext/><w:spacing w:after="120"/></w:pPr><w:r><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
        xml_escape(text)
    )
}

fn empty_paragraph() -> &'static str {
    r#"<w:p><w:pPr><w:spacing w:after="80"/></w:pPr></w:p>"#
}

fn page_break() -> &'static str {
    r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#
}

fn heading(text: &str, level: u8) -> String {
    paragraph(
        text,
        Some(if level == 1 { "Heading1" } else { "Heading2" }),
        false,
    )
}

fn caption(text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:spacing w:before="120" w:after="80"/><w:keepNext/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t>{}</w:t></w:r></w:p>"#,
        xml_escape(text)
    )
}

fn result_paragraph(text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:spacing w:before="160" w:after="120"/></w:pPr><w:r><w:rPr><w:b/><w:sz w:val="24"/></w:rPr><w:t>{}</w:t></w:r></w:p>"#,
        xml_escape(text)
    )
}

fn final_result_paragraph(text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:keepNext/><w:spacing w:before="160" w:after="120"/></w:pPr><w:r><w:rPr><w:b/><w:sz w:val="24"/></w:rPr><w:t>{}</w:t></w:r></w:p>"#,
        xml_escape(text)
    )
}

fn calculation_paragraph(text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:spacing w:before="80" w:after="80"/></w:pPr><w:r><w:t>{}</w:t></w:r></w:p>"#,
        xml_escape(text)
    )
}

fn math_paragraph(text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:jc w:val="center"/><w:spacing w:before="80" w:after="80"/></w:pPr><w:r><w:t>{}</w:t></w:r></w:p>"#,
        xml_escape(text)
    )
}

fn table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut xml = String::from(
        r#"<w:tbl><w:tblPr><w:tblW w:w="5000" w:type="pct"/><w:tblLayout w:type="autofit"/><w:tblBorders><w:top w:val="single" w:sz="4" w:color="D9D9D9"/><w:left w:val="single" w:sz="4" w:color="D9D9D9"/><w:bottom w:val="single" w:sz="4" w:color="D9D9D9"/><w:right w:val="single" w:sz="4" w:color="D9D9D9"/><w:insideH w:val="single" w:sz="4" w:color="D9D9D9"/><w:insideV w:val="single" w:sz="4" w:color="D9D9D9"/></w:tblBorders><w:tblCellMar><w:top w:w="90" w:type="dxa"/><w:left w:w="90" w:type="dxa"/><w:bottom w:w="90" w:type="dxa"/><w:right w:w="90" w:type="dxa"/></w:tblCellMar></w:tblPr>"#,
    );
    xml.push_str("<w:tblGrid>");
    let column_width = 10_224 / headers.len().max(1);
    for _ in headers {
        xml.push_str(&format!(r#"<w:gridCol w:w="{column_width}"/>"#));
    }
    xml.push_str("</w:tblGrid>");
    xml.push_str("<w:tr><w:trPr><w:tblHeader/></w:trPr>");
    for header in headers {
        xml.push_str(&table_cell(header, true, false));
    }
    xml.push_str("</w:tr>");
    for (row_index, row) in rows.iter().enumerate() {
        xml.push_str("<w:tr>");
        for value in row {
            xml.push_str(&table_cell(value, false, row_index % 2 == 1));
        }
        xml.push_str("</w:tr>");
    }
    xml.push_str("</w:tbl>");
    xml
}

fn table_cell(text: &str, header: bool, shaded: bool) -> String {
    let fill = if header {
        r#"<w:shd w:val="clear" w:color="auto" w:fill="1F4E78"/>"#
    } else if shaded {
        r#"<w:shd w:val="clear" w:color="auto" w:fill="EAF2F8"/>"#
    } else {
        ""
    };
    let run_properties = if header {
        r#"<w:rPr><w:b/><w:color w:val="FFFFFF"/><w:sz w:val="18"/></w:rPr>"#
    } else {
        r#"<w:rPr><w:sz w:val="18"/></w:rPr>"#
    };
    format!(
        r#"<w:tc><w:tcPr><w:vAlign w:val="center"/>{fill}</w:tcPr><w:p><w:pPr><w:jc w:val="center"/><w:spacing w:after="0"/></w:pPr><w:r>{run_properties}<w:t xml:space="preserve">{}</w:t></w:r></w:p></w:tc>"#,
        xml_escape(text)
    )
}

fn image_paragraph() -> &'static str {
    r#"<w:p><w:pPr><w:jc w:val="center"/><w:keepNext/></w:pPr><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="5943600" cy="3863340"/><wp:docPr id="1" name="Расчётная схема" descr="Геометрия рамы с размерами и выбранной точкой"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="frame.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId2"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="5943600" cy="3863340"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn content_types_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/></Types>"#
}

fn package_relationships_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml"/></Relationships>"#
}

fn document_relationships_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/frame.png"/></Relationships>"#
}

fn core_properties_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Расчёт перемещений плоской стержневой рамы</dc:title><dc:creator>Mohr Frame</dc:creator><dc:subject>Строительная механика</dc:subject></cp:coreProperties>"#
}

fn app_properties_xml() -> &'static str {
    concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><Application>Mohr Frame</Application><AppVersion>"#,
        env!("CARGO_PKG_VERSION"),
        r#"</AppVersion></Properties>"#
    )
}

fn styles_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="Times New Roman" w:cs="Times New Roman"/><w:sz w:val="24"/><w:szCs w:val="24"/><w:color w:val="000000"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="276" w:lineRule="auto"/><w:jc w:val="both"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:jc w:val="center"/><w:spacing w:before="0" w:after="280"/></w:pPr><w:rPr><w:b/><w:color w:val="000000"/><w:sz w:val="32"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="280" w:after="120"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:color w:val="000000"/><w:sz w:val="28"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="220" w:after="100"/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:color w:val="000000"/><w:sz w:val="25"/></w:rPr></w:style></w:styles>"#
}

fn render_scheme_png(model: &StructuralModel) -> Result<Vec<u8>, String> {
    render_scheme_png_with_inactive_members(model, &[])
}

fn render_scheme_png_with_inactive_members(
    model: &StructuralModel,
    inactive_members: &[usize],
) -> Result<Vec<u8>, String> {
    let mut image = RgbImage::from_pixel(
        REPORT_IMAGE_WIDTH,
        REPORT_IMAGE_HEIGHT,
        Rgb([255, 255, 255]),
    );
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
    let min_y = model
        .nodes
        .iter()
        .map(|node| node.position.y)
        .fold(f64::INFINITY, f64::min);
    let max_y = model
        .nodes
        .iter()
        .map(|node| node.position.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let range_x = (max_x - min_x).max(1.0);
    let range_y = (max_y - min_y).max(1.0);
    let scale = ((REPORT_IMAGE_WIDTH as f64 - 260.0) / range_x)
        .min((REPORT_IMAGE_HEIGHT as f64 - 190.0) / range_y);
    let content_width = range_x * scale;
    let content_height = range_y * scale;
    let offset_x = (REPORT_IMAGE_WIDTH as f64 - content_width) / 2.0;
    let offset_y = (REPORT_IMAGE_HEIGHT as f64 - content_height) / 2.0;
    let map = |x: f64, y: f64| -> (i32, i32) {
        (
            (offset_x + (x - min_x) * scale).round() as i32,
            (REPORT_IMAGE_HEIGHT as f64 - offset_y - (y - min_y) * scale).round() as i32,
        )
    };
    let center = (
        REPORT_IMAGE_WIDTH as f64 / 2.0,
        REPORT_IMAGE_HEIGHT as f64 / 2.0,
    );
    let ink = Rgb([30, 36, 44]);
    let dimension = Rgb([95, 105, 115]);
    let accent = Rgb([230, 169, 25]);

    for (rod_index, rod) in model.rods.iter().enumerate() {
        let start_node = &model.nodes[rod.start_node];
        let end_node = &model.nodes[rod.end_node];
        let a = map(start_node.position.x, start_node.position.y);
        let b = map(end_node.position.x, end_node.position.y);
        if inactive_members.contains(&rod_index) {
            let inactive_ink = Rgb([148, 155, 164]);
            for segment in (0..18).step_by(2) {
                let at = |t: f64| {
                    (
                        (f64::from(a.0) + f64::from(b.0 - a.0) * t).round() as i32,
                        (f64::from(a.1) + f64::from(b.1 - a.1) * t).round() as i32,
                    )
                };
                draw_line(
                    &mut image,
                    at(f64::from(segment) / 18.0),
                    at(f64::from(segment + 1) / 18.0),
                    inactive_ink,
                    2,
                );
            }
            draw_text_centered(
                &mut image,
                &format!("{}: разрез", rod.id),
                ((a.0 + b.0) / 2, (a.1 + b.1) / 2 - 18),
                2,
                inactive_ink,
            );
            continue;
        }
        draw_line(&mut image, a, b, ink, 4);

        let dx = (b.0 - a.0) as f64;
        let dy = (b.1 - a.1) as f64;
        let pixel_length = dx.hypot(dy).max(1.0);
        let ux = dx / pixel_length;
        let uy = dy / pixel_length;
        let mut px = -uy;
        let mut py = ux;
        let midpoint = ((a.0 + b.0) as f64 / 2.0, (a.1 + b.1) as f64 / 2.0);
        if (midpoint.0 - center.0) * px + (midpoint.1 - center.1) * py < 0.0 {
            px = -px;
            py = -py;
        }
        let offset = 42.0;
        let da = (
            (a.0 as f64 + px * offset).round() as i32,
            (a.1 as f64 + py * offset).round() as i32,
        );
        let db = (
            (b.0 as f64 + px * offset).round() as i32,
            (b.1 as f64 + py * offset).round() as i32,
        );
        draw_line(
            &mut image,
            a,
            (
                (a.0 as f64 + px * (offset + 10.0)).round() as i32,
                (a.1 as f64 + py * (offset + 10.0)).round() as i32,
            ),
            dimension,
            1,
        );
        draw_line(
            &mut image,
            b,
            (
                (b.0 as f64 + px * (offset + 10.0)).round() as i32,
                (b.1 as f64 + py * (offset + 10.0)).round() as i32,
            ),
            dimension,
            1,
        );
        draw_line(&mut image, da, db, dimension, 1);
        for point in [da, db] {
            let tick = (ux + px, uy + py);
            draw_line(
                &mut image,
                (
                    (point.0 as f64 - tick.0 * 8.0).round() as i32,
                    (point.1 as f64 - tick.1 * 8.0).round() as i32,
                ),
                (
                    (point.0 as f64 + tick.0 * 8.0).round() as i32,
                    (point.1 as f64 + tick.1 * 8.0).round() as i32,
                ),
                dimension,
                2,
            );
        }
        let length_text = format_number(model.rod_length(rod)?);
        draw_text_centered(
            &mut image,
            &length_text,
            (
                (da.0 + db.0) / 2 + (px * 13.0) as i32,
                (da.1 + db.1) / 2 + (py * 13.0) as i32,
            ),
            3,
            dimension,
        );
        draw_text_centered(
            &mut image,
            &rod.id,
            (
                (a.0 + b.0) / 2 - (px * 18.0) as i32,
                (a.1 + b.1) / 2 - (py * 18.0) as i32,
            ),
            3,
            ink,
        );
    }

    for (index, node) in model.nodes.iter().enumerate() {
        let point = map(node.position.x, node.position.y);
        if index == model.target_node {
            draw_circle(&mut image, point, 13, accent, 3);
        }
        let radius = if model.is_internal_hinge_node(index) {
            9
        } else {
            6
        };
        draw_filled_circle(&mut image, point, radius, Rgb([255, 255, 255]));
        draw_circle(&mut image, point, radius, ink, 2);
        draw_text(&mut image, &node.id, (point.0 + 10, point.1 + 8), 3, ink);
    }

    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(image)
        .write_to(&mut bytes, ImageFormat::Png)
        .map_err(|error| format!("не удалось подготовить изображение схемы: {error}"))?;
    Ok(bytes.into_inner())
}

fn set_pixel(image: &mut RgbImage, x: i32, y: i32, color: Rgb<u8>) {
    if x >= 0 && y >= 0 && x < image.width() as i32 && y < image.height() as i32 {
        image.put_pixel(x as u32, y as u32, color);
    }
}

fn draw_line(image: &mut RgbImage, start: (i32, i32), end: (i32, i32), color: Rgb<u8>, width: i32) {
    let (mut x0, mut y0) = start;
    let (x1, y1) = end;
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    loop {
        let radius = width.saturating_sub(1) / 2;
        for ox in -radius..=radius {
            for oy in -radius..=radius {
                set_pixel(image, x0 + ox, y0 + oy, color);
            }
        }
        if x0 == x1 && y0 == y1 {
            break;
        }
        let twice = 2 * error;
        if twice >= dy {
            error += dy;
            x0 += sx;
        }
        if twice <= dx {
            error += dx;
            y0 += sy;
        }
    }
}

fn draw_report_arrow(
    image: &mut RgbImage,
    start: (i32, i32),
    end: (i32, i32),
    color: Rgb<u8>,
    width: i32,
) {
    draw_line(image, start, end, color, width);
    let dx = f64::from(end.0 - start.0);
    let dy = f64::from(end.1 - start.1);
    let length = dx.hypot(dy);
    if length <= 1e-8 {
        return;
    }
    let ux = dx / length;
    let uy = dy / length;
    for sign in [-1.0, 1.0] {
        let wing = (
            (f64::from(end.0) - ux * 12.0 + sign * uy * 6.0).round() as i32,
            (f64::from(end.1) - uy * 12.0 - sign * ux * 6.0).round() as i32,
        );
        draw_line(image, end, wing, color, width);
    }
}

fn draw_report_moment(image: &mut RgbImage, center: (i32, i32), sign: f64, color: Rgb<u8>) {
    let radius = 30.0;
    let first = -2.4_f64;
    let step = sign * 4.5 / 28.0;
    let at = |angle: f64| -> (i32, i32) {
        (
            (f64::from(center.0) + radius * angle.cos()).round() as i32,
            (f64::from(center.1) + radius * angle.sin()).round() as i32,
        )
    };
    for i in 1..=28 {
        draw_line(
            image,
            at(first + step * f64::from(i - 1)),
            at(first + step * f64::from(i)),
            color,
            3,
        );
    }
    draw_report_arrow(
        image,
        at(first + step * 27.0),
        at(first + step * 28.0),
        color,
        3,
    );
}

fn draw_filled_circle(image: &mut RgbImage, center: (i32, i32), radius: i32, color: Rgb<u8>) {
    for y in -radius..=radius {
        for x in -radius..=radius {
            if x * x + y * y <= radius * radius {
                set_pixel(image, center.0 + x, center.1 + y, color);
            }
        }
    }
}

fn draw_circle(image: &mut RgbImage, center: (i32, i32), radius: i32, color: Rgb<u8>, width: i32) {
    let outer = radius * radius;
    let inner_radius = (radius - width).max(0);
    let inner = inner_radius * inner_radius;
    for y in -radius..=radius {
        for x in -radius..=radius {
            let distance = x * x + y * y;
            if distance <= outer && distance >= inner {
                set_pixel(image, center.0 + x, center.1 + y, color);
            }
        }
    }
}

fn draw_text_centered(
    image: &mut RgbImage,
    text: &str,
    center: (i32, i32),
    scale: i32,
    color: Rgb<u8>,
) {
    let width = text_width(text, scale);
    draw_text(
        image,
        text,
        (center.0 - width / 2, center.1 - 4 * scale),
        scale,
        color,
    );
}

fn draw_text(image: &mut RgbImage, text: &str, origin: (i32, i32), scale: i32, color: Rgb<u8>) {
    let mut cursor = origin.0;
    for character in text.chars() {
        let glyph = glyph(character.to_ascii_uppercase());
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..5 {
                if bits & (1 << (4 - column)) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            set_pixel(
                                image,
                                cursor + column * scale + sx,
                                origin.1 + row as i32 * scale + sy,
                                color,
                            );
                        }
                    }
                }
            }
        }
        cursor += 6 * scale;
    }
}

fn text_width(text: &str, scale: i32) -> i32 {
    (text.chars().count() as i32 * 6 - 1).max(0) * scale
}

fn glyph(character: char) -> [u8; 7] {
    match character {
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 2, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '=' => [0, 0, 31, 0, 31, 0, 0],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        ',' => [0, 0, 0, 0, 0, 12, 8],
        '/' => [1, 2, 2, 4, 8, 8, 16],
        ' ' => [0; 7],
        _ => [14, 17, 1, 2, 4, 0, 4],
    }
}

#[derive(Default)]
struct StoredZip {
    bytes: Vec<u8>,
    entries: Vec<ZipEntry>,
}

struct ZipEntry {
    name: String,
    crc32: u32,
    size: u32,
    offset: u32,
}

impl StoredZip {
    fn add(&mut self, name: &str, data: &[u8]) {
        let offset = self.bytes.len() as u32;
        let crc32 = crc32(data);
        let size = data.len() as u32;
        write_u32(&mut self.bytes, 0x0403_4b50);
        write_u16(&mut self.bytes, 20);
        write_u16(&mut self.bytes, 0);
        write_u16(&mut self.bytes, 0);
        write_u16(&mut self.bytes, 0);
        write_u16(&mut self.bytes, 0);
        write_u32(&mut self.bytes, crc32);
        write_u32(&mut self.bytes, size);
        write_u32(&mut self.bytes, size);
        write_u16(&mut self.bytes, name.len() as u16);
        write_u16(&mut self.bytes, 0);
        self.bytes.extend_from_slice(name.as_bytes());
        self.bytes.extend_from_slice(data);
        self.entries.push(ZipEntry {
            name: name.into(),
            crc32,
            size,
            offset,
        });
    }

    fn finish(mut self) -> Result<Vec<u8>, String> {
        let entry_count = u16::try_from(self.entries.len())
            .map_err(|_| "в отчёте слишком много файлов".to_string())?;
        let central_offset = self.bytes.len() as u32;
        for entry in &self.entries {
            write_u32(&mut self.bytes, 0x0201_4b50);
            write_u16(&mut self.bytes, 20);
            write_u16(&mut self.bytes, 20);
            write_u16(&mut self.bytes, 0);
            write_u16(&mut self.bytes, 0);
            write_u16(&mut self.bytes, 0);
            write_u16(&mut self.bytes, 0);
            write_u32(&mut self.bytes, entry.crc32);
            write_u32(&mut self.bytes, entry.size);
            write_u32(&mut self.bytes, entry.size);
            write_u16(&mut self.bytes, entry.name.len() as u16);
            write_u16(&mut self.bytes, 0);
            write_u16(&mut self.bytes, 0);
            write_u16(&mut self.bytes, 0);
            write_u16(&mut self.bytes, 0);
            write_u32(&mut self.bytes, 0);
            write_u32(&mut self.bytes, entry.offset);
            self.bytes.extend_from_slice(entry.name.as_bytes());
        }
        let central_size = self.bytes.len() as u32 - central_offset;
        write_u32(&mut self.bytes, 0x0605_4b50);
        write_u16(&mut self.bytes, 0);
        write_u16(&mut self.bytes, 0);
        write_u16(&mut self.bytes, entry_count);
        write_u16(&mut self.bytes, entry_count);
        write_u32(&mut self.bytes, central_size);
        write_u32(&mut self.bytes, central_offset);
        write_u16(&mut self.bytes, 0);
        Ok(self.bytes)
    }
}

fn write_u16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn write_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = 0_u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fem::{FemProject, SupportKind};
    use crate::force_method::{ForceMethodRequest, HingeCut, SectionCut, SupportRelease};
    use crate::{
        DiagramKind, FiberSide, Node, Ordinate, Point, Rod, SupportDirection, SupportMotion,
    };
    use quick_xml::{events::Event, name::ResolveResult, NsReader};
    use std::io::Read;
    use zip::ZipArchive;

    fn assert_valid_docx_parts(bytes: &[u8]) {
        let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
        for index in 0..archive.len() {
            let mut part = archive.by_index(index).unwrap();
            let name = part.name().unwrap().into_owned();
            if !name.ends_with(".xml") && !name.ends_with(".rels") {
                continue;
            }
            let mut xml = String::new();
            part.read_to_string(&mut xml).unwrap();
            let mut reader = NsReader::from_str(&xml);
            loop {
                let (namespace, event) = reader.read_resolved_event().unwrap();
                assert!(
                    !matches!(namespace, ResolveResult::Unknown(_)),
                    "необъявленное пространство имён в {name}"
                );
                if matches!(event, Event::Eof) {
                    break;
                }
            }
            if name == "word/document.xml" {
                assert_eq!(
                    xml.matches("<w:tbl>").count(),
                    xml.matches("<w:tblGrid>").count(),
                    "у каждой таблицы должна быть сетка"
                );
            }
        }
    }

    #[test]
    fn force_method_report_contains_schemes_equations_products_and_checks() {
        let model = model();
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].support = SupportKind::Roller;
        input.nodes[1].normal_deg = 90.0;
        input.nodes[1].fy = -5.0;
        input.members[0].ea = 1000.0;
        input.members[0].ei = 10.0;
        let result = crate::force_method::calculate(
            &model,
            &input,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "B".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                include_axial: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(result.redundants[0].abs() > 1.0);
        let bytes = build_force_method_word_report(&model, &input, &result).unwrap();
        assert_valid_docx_parts(&bytes);
        let mut archive = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        for expected in [
            "Исходная схема",
            "Основная система",
            "Единичные заменяющие системы",
            "Канонические уравнения",
            "Перемножение эпюр",
            "Решение канонической системы",
            "Итоговые реакции",
            "Проверки",
        ] {
            assert!(xml.contains(expected), "{expected} отсутствует в отчёте");
        }
        let reaction_section = xml
            .split("Итоговые реакции численного вклада")
            .nth(1)
            .unwrap();
        let reaction_table = &reaction_section[..reaction_section.find("</w:tbl>").unwrap()];
        let expected_reaction = format!(
            "<w:t xml:space=\"preserve\">{}</w:t>",
            format_number(result.final_case.reactions[1][1])
        );
        assert!(
            reaction_table.contains(&expected_reaction),
            "в отчёте реакция освобождённой опоры должна совпадать с расчётом ядра"
        );
        assert!(
            archive
                .file_names()
                .filter_map(Result::ok)
                .filter(|name| name.ends_with(".png"))
                .count()
                >= 4
        );

        let mut png = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(RgbImage::from_pixel(2, 2, Rgb([12, 34, 56])))
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let custom = build_force_method_word_report_with_diagrams(
            &model,
            &input,
            &result,
            &[ForceReportDiagram {
                stage: 0,
                unit_case: 0,
                field: 0,
                png: png.clone(),
            }],
        )
        .unwrap();
        let mut archive = ZipArchive::new(Cursor::new(&custom)).unwrap();
        let found = (0..archive.len()).any(|index| {
            let mut part = archive.by_index(index).unwrap();
            if !part.name().unwrap().ends_with(".png") {
                return false;
            }
            let mut bytes = Vec::new();
            part.read_to_end(&mut bytes).unwrap();
            bytes == png
        });
        assert!(
            found,
            "Qt-изображение эпюры должно входить в DOCX без перерисовки"
        );

        let mut three_unknowns = result.clone();
        three_unknowns.educational_rounding = false;
        three_unknowns.equations = [
            ([4.0, 1.0, 1.0], -9.0),
            ([1.0, 3.0, 1.0], -10.0),
            ([1.0, 1.0, 2.0], -9.0),
        ]
        .into_iter()
        .map(
            |(coefficients, free_term)| crate::force_method::CanonicalEquation {
                coefficients: coefficients.to_vec(),
                free_term,
                result: 0.0,
                residual: 0.0,
            },
        )
        .collect();
        three_unknowns.redundants = vec![1.0, 2.0, 3.0];
        let steps = method_gaussian_details(&three_unknowns).unwrap();
        assert!(
            steps.contains("7 − (1)·X3 = 7 − (3) = 4"),
            "при нескольких вычитаниях обратный ход должен показывать текущую правую часть"
        );
    }

    #[test]
    fn force_method_report_preserves_small_nonzero_integrals() {
        let model = model();
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].support = SupportKind::Roller;
        input.nodes[1].normal_deg = 90.0;
        input.nodes[1].fy = -5.0;
        input.members[0].ei = 1e12;
        let result = crate::force_method::calculate(
            &model,
            &input,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "B".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            result.terms[0][0][0].total.abs() > 0.0 && result.terms[0][0][0].total.abs() < 1e-8
        );
        let details = method_piecewise_product_details(
            &result.unit_cases[0].members[0],
            &result.unit_cases[0].members[0],
            0,
            &result.terms[0][0][0],
            &MethodProductContext {
                model: &model,
                input: &input,
                scale: result.flexibility_scale,
                include_axial: result.used_axial,
                educational: result.educational_rounding,
            },
        )
        .unwrap();
        assert!(details.contains("Стержень"));
        assert!(
            details.contains("e-"),
            "малый интеграл должен быть записан явно"
        );
    }

    #[test]
    fn unified_report_includes_method_before_displacements() {
        let model = model();
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.target_node_id = "B".into();
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].support = SupportKind::Roller;
        input.nodes[1].normal_deg = 90.0;
        input.nodes[1].fy = -5.0;
        input.members[0].ea = 1000.0;
        input.members[0].ei = 10.0;
        let fem = input.solve(&model).unwrap();
        let method = crate::force_method::calculate(
            &model,
            &input,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "B".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                include_axial: true,
                ..Default::default()
            },
        )
        .unwrap();
        let bytes = build_unified_word_report_with_force_method(
            &model,
            &input,
            &fem,
            Some(&method),
            Rigidity::Symbolic,
            ThermalExpansion::Symbolic,
            EffectsSelection {
                force: true,
                thermal: false,
                kinematic: false,
            },
            None,
        )
        .unwrap();
        assert_valid_docx_parts(&bytes);
        let mut archive = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(xml.contains("Грузовые эпюры на расчётной схеме"));
        let method_pos = xml.find("Расчёт методом сил").unwrap();
        let displacement_pos = xml.find("Расчёт силовых перемещений").unwrap();
        assert!(method_pos < displacement_pos);
        assert!(xml.contains("Канонические уравнения"));
        assert!(!xml.contains("1. Исходная схема"));
    }

    #[test]
    fn force_method_report_handles_complex_hinge_cut() {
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
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.nodes[0].support = SupportKind::Pin;
        input.nodes[2].support = SupportKind::Fixed;
        input.nodes[3].support = SupportKind::Pin;
        input.nodes[1].fy = -10.0;
        for member in &mut input.members {
            member.ea = 1000.0;
            member.ei = 100.0;
        }
        let result = crate::force_method::calculate(
            &model,
            &input,
            &ForceMethodRequest {
                hinge_cuts: vec![HingeCut {
                    node_id: "B".into(),
                    separated_rods: vec!["BC".into()],
                }],
                include_axial: true,
                ..Default::default()
            },
        )
        .unwrap();
        let bytes = build_force_method_word_report(&model, &input, &result).unwrap();
        assert_valid_docx_parts(&bytes);
        let mut archive = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(xml.contains("B·разрез"));
        assert!(xml.contains("разрез X"));
        assert!(xml.contains("разрез Y"));
    }

    #[test]
    fn force_method_report_marks_inextensible_cut_and_draws_removed_member() {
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
        model.rods.swap(2, 5);
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.nodes[0].support = SupportKind::Pin;
        input.nodes[5].support = SupportKind::Roller;
        input.nodes[1].fx = -10.0;
        input.nodes[4].fx = 10.0;
        for member in &mut input.members {
            member.ea = 1000.0;
            member.ei = 100.0;
        }
        let result = crate::force_method::calculate(
            &model,
            &input,
            &ForceMethodRequest {
                member_cuts: vec!["R5".into()],
                include_axial: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_ne!(
            render_scheme_png(&result.primary_model).unwrap(),
            render_scheme_png_with_inactive_members(&result.primary_model, &result.cut_members)
                .unwrap()
        );
        let bytes = build_force_method_word_report(&model, &input, &result).unwrap();
        assert_valid_docx_parts(&bytes);
        let mut archive = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(xml.contains("Механический вклад L/EA не вводится"));
        assert!(xml.contains("Стержень R5"));
        assert!(xml.contains("Единичные силы для X1"));
    }

    #[test]
    fn force_method_report_details_both_parts_of_full_section_cut() {
        let model = StructuralModel {
            nodes: [
                Node {
                    id: "A".into(),
                    position: Point { x: 0.0, y: 0.0 },
                },
                Node {
                    id: "B".into(),
                    position: Point { x: 6.0, y: 0.0 },
                },
            ]
            .into_iter()
            .collect(),
            rods: vec![Rod::blank("AB".into(), 0, 1)],
            target_node: 0,
            ..Default::default()
        };
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].support = SupportKind::Fixed;
        input.members[0].ea = 1000.0;
        input.members[0].ei = 100.0;
        input.members[0].qy = -2.0;
        let result = crate::force_method::calculate(
            &model,
            &input,
            &ForceMethodRequest {
                section_cuts: vec![SectionCut {
                    rod_id: "AB".into(),
                    position: 0.5,
                }],
                include_axial: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result.section_cuts.len(), 1);
        assert_eq!(result.actions.len(), 3);
        let bytes = build_force_method_word_report(&model, &input, &result).unwrap();
        assert_valid_docx_parts(&bytes);
        let mut archive = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        for expected in [
            "Стержень AB",
            "AB·L",
            "AB·R",
            "часть до сечения",
            "часть после сечения",
            "Mᶻ",
            "X3",
        ] {
            assert!(xml.contains(expected), "{expected} отсутствует в отчёте");
        }
    }

    #[test]
    fn force_method_educational_report_shows_scaled_piece_integrals() {
        let model = model();
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].support = SupportKind::Roller;
        input.nodes[1].normal_deg = 90.0;
        input.nodes[1].fy = -5.0;
        input.members[0].ea = 1000.0;
        input.members[0].ei = 1.0e6;
        input.members[0].point_loads.push(crate::fem::PointLoad {
            xi: 0.5,
            fx: 0.0,
            fy: -2.0,
            mz: 0.0,
        });
        let result = crate::force_method::calculate(
            &model,
            &input,
            &ForceMethodRequest {
                support_releases: vec![SupportRelease {
                    node_id: "B".into(),
                    primary_support: SupportKind::Free,
                    primary_normal_deg: 90.0,
                }],
                educational_rounding: true,
                include_axial: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(result.terms[0][1][0].parts.len() >= 2);
        let bytes = build_force_method_word_report(&model, &input, &result).unwrap();
        assert_valid_docx_parts(&bytes);
        let mut archive = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(xml.contains("EI_ref"));
        assert!(xml.contains("до округления"));
        assert!(xml.contains("суммарный записанный вклад"));
    }

    fn zero() -> Diagram {
        Diagram::new(
            DiagramKind::Linear,
            Ordinate::from_signed(0.0).unwrap(),
            Ordinate::from_signed(0.0).unwrap(),
            None,
            None,
            false,
        )
        .unwrap()
    }

    fn model() -> StructuralModel {
        StructuralModel {
            nodes: vec![
                Node {
                    id: "A".into(),
                    position: Point { x: 0.0, y: 0.0 },
                },
                Node {
                    id: "B".into(),
                    position: Point { x: 2.0, y: 0.0 },
                },
            ],
            rods: vec![Rod {
                id: "AB".into(),
                start_node: 0,
                end_node: 1,
                legacy_tie_on_load: false,
                local_axis_inverted: false,
                release_start_moment: false,
                release_end_moment: false,
                rigidity_preset_id: None,
                stiffness_preset_id: None,
                thermal_preset_id: None,
                rigidity_factor: 1.0,
                section_height: 0.5,
                thermal_expansion_factor: 1.0,
                temperature: None,
                normal_diagram: zero(),
                shear_diagram: zero(),
                load_diagram: Diagram::new(
                    DiagramKind::Linear,
                    Ordinate::new(1.0, FiberSide::LowerOrRight).unwrap(),
                    Ordinate::new(1.0, FiberSide::LowerOrRight).unwrap(),
                    None,
                    None,
                    false,
                )
                .unwrap(),
                unit_x_diagram: zero(),
                unit_y_diagram: zero(),
                unit_rotation_diagram: zero(),
                unit_normal_x_diagram: zero(),
                unit_normal_y_diagram: zero(),
                unit_normal_rotation_diagram: zero(),
            }],
            target_node: 1,
            local_axis_mode: crate::LocalAxisMode::EndpointOrder,
            rigidity_presets: Vec::new(),
            stiffness_presets: Vec::new(),
            thermal_presets: Vec::new(),
            supports: Vec::new(),
        }
    }

    #[test]
    fn report_is_a_docx_container_with_document_and_image() {
        let mut model = model();
        model.rods[0].unit_rotation_diagram = model.rods[0].load_diagram.clone();
        model.rods[0].temperature = Some(crate::TemperatureLoad {
            upper_or_left: 20.0,
            lower_or_right: 10.0,
        });
        let bytes = build_word_report(
            &model,
            Rigidity::Symbolic,
            ThermalExpansion::Symbolic,
            EffectsSelection {
                force: true,
                thermal: true,
                kinematic: false,
            },
        )
        .unwrap();
        assert_valid_docx_parts(&bytes);
        assert!(bytes.starts_with(b"PK\x03\x04"));
        assert!(bytes
            .windows("word/document.xml".len())
            .any(|part| part == b"word/document.xml"));
        assert!(bytes
            .windows("word/media/frame.png".len())
            .any(|part| part == b"word/media/frame.png"));
        assert!(bytes
            .windows("Поворот точки".len())
            .any(|part| part == "Поворот точки".as_bytes()));
        assert!(bytes
            .windows("Температурное".len())
            .any(|part| part == "Температурное".as_bytes()));
        assert!(bytes
            .windows("ИТОГО".len())
            .any(|part| part == "ИТОГО".as_bytes()));
        assert!(bytes
            .windows("kα".len())
            .any(|part| part == "kα".as_bytes()));
    }

    #[test]
    fn word_report_marks_classroom_rounding_mode() {
        let mut model = model();
        model.rods[0].unit_x_diagram = model.rods[0].load_diagram.clone();
        let bytes = build_word_report_with_rounding(
            &model,
            Rigidity::Symbolic,
            ThermalExpansion::Symbolic,
            EffectsSelection {
                force: true,
                thermal: false,
                kinematic: false,
            },
            Some(2),
        )
        .unwrap();
        assert!(bytes
            .windows("Учебный режим".len())
            .any(|part| part == "Учебный режим".as_bytes()));
    }

    #[test]
    fn empty_rotation_and_temperature_are_omitted_from_report() {
        let mut model = model();
        model.rods[0].unit_x_diagram = model.rods[0].load_diagram.clone();
        let bytes = build_word_report(
            &model,
            Rigidity::Symbolic,
            ThermalExpansion::Symbolic,
            EffectsSelection {
                force: true,
                thermal: true,
                kinematic: false,
            },
        )
        .unwrap();
        assert!(bytes
            .windows("Горизонтальное перемещение".len())
            .any(|w| w == "Горизонтальное перемещение".as_bytes()));
        assert!(!bytes
            .windows("Поворот точки".len())
            .any(|w| w == "Поворот точки".as_bytes()));
        assert!(!bytes
            .windows("Расчёт температурных перемещений".len())
            .any(|w| w == "Расчёт температурных перемещений".as_bytes()));
        assert!(!bytes.windows("φ(T)".len()).any(|w| w == "φ(T)".as_bytes()));
    }

    #[test]
    fn total_respects_selected_effects_and_symbolic_parameters() {
        let force = CalculationResult {
            contributions: Vec::new(),
            numerator: 6.0,
            numeric_part: 0.0,
            rigidity: Rigidity::Symbolic,
            symbolic_base: "EI",
        };
        let thermal = ThermalCalculationResult {
            contributions: Vec::new(),
            coefficient: 2.0,
            numeric_part: 0.0,
            expansion: ThermalExpansion::Symbolic,
        };
        assert_eq!(
            combined_value(
                &force,
                &thermal,
                0.0,
                EffectsSelection {
                    force: true,
                    thermal: true,
                    kinematic: false,
                }
            ),
            "6 / EI + α · 2"
        );
        assert_eq!(
            combined_value(
                &force,
                &thermal,
                0.0,
                EffectsSelection {
                    force: false,
                    thermal: true,
                    kinematic: false,
                }
            ),
            "α · 2"
        );
    }

    #[test]
    fn disabled_mixed_effect_does_not_contribute_numeric_part() {
        let force = CalculationResult {
            contributions: vec![],
            numerator: 6.0,
            numeric_part: 0.5,
            rigidity: Rigidity::Symbolic,
            symbolic_base: "EI",
        };
        let thermal = ThermalCalculationResult {
            contributions: vec![],
            coefficient: 2.0,
            numeric_part: 0.25,
            expansion: ThermalExpansion::Symbolic,
        };
        assert_eq!(
            combined_value(
                &force,
                &thermal,
                0.0,
                EffectsSelection {
                    force: false,
                    thermal: true,
                    kinematic: false
                }
            ),
            "α · 2 + 0.25"
        );
        assert_eq!(
            combined_value(
                &force,
                &thermal,
                0.0,
                EffectsSelection {
                    force: true,
                    thermal: false,
                    kinematic: false
                }
            ),
            "6 / EI + 0.5"
        );
    }

    #[test]
    fn mixed_symbolic_and_numeric_effects_are_summed_once() {
        let force = CalculationResult {
            contributions: Vec::new(),
            numerator: 6.0,
            numeric_part: 0.0,
            rigidity: Rigidity::numeric(2.0).unwrap(),
            symbolic_base: "EI",
        };
        let thermal = ThermalCalculationResult {
            contributions: Vec::new(),
            coefficient: 2.0,
            numeric_part: 0.0,
            expansion: ThermalExpansion::Symbolic,
        };
        assert_eq!(
            combined_value(
                &force,
                &thermal,
                -1.0,
                EffectsSelection {
                    force: true,
                    thermal: true,
                    kinematic: true
                }
            ),
            "α · 2 + 2"
        );
    }

    #[test]
    fn report_includes_kinematic_section_only_when_selected() {
        let mut model = model();
        model.supports.push(SupportMotion {
            node: 0,
            direction: SupportDirection::Horizontal,
            normal_deg: 90.0,
            displacement: 0.5,
            unit_x_reaction: -2.0,
            unit_y_reaction: 0.0,
            unit_rotation_reaction: 0.0,
        });
        let selected = build_word_report(
            &model,
            Rigidity::Symbolic,
            ThermalExpansion::Symbolic,
            EffectsSelection {
                force: false,
                thermal: false,
                kinematic: true,
            },
        )
        .unwrap();
        let excluded = build_word_report(
            &model,
            Rigidity::Symbolic,
            ThermalExpansion::Symbolic,
            EffectsSelection {
                force: true,
                thermal: false,
                kinematic: false,
            },
        )
        .unwrap();
        let heading = "Расчёт кинематических перемещений".as_bytes();
        assert!(selected.windows(heading.len()).any(|part| part == heading));
        assert!(!excluded.windows(heading.len()).any(|part| part == heading));
        let thermal_heading = "Расчёт температурных перемещений".as_bytes();
        assert!(!selected
            .windows(thermal_heading.len())
            .any(|part| part == thermal_heading));
    }

    #[test]
    fn xml_escaping_preserves_valid_markup() {
        assert_eq!(xml_escape("A&B<1>"), "A&amp;B&lt;1&gt;");
    }

    #[test]
    fn fem_report_respects_section_checkboxes_and_contains_unit_images() {
        let model = model();
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.target_node_id = "B".into();
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].fy = -1.0;
        input.members[0].ea = 1000.0;
        input.members[0].ei = 10.0;
        let result = input.solve(&model).unwrap();
        let full =
            build_fem_word_report(&model, &input, &result, FemReportSections::default()).unwrap();
        assert_valid_docx_parts(&full);
        assert!(full.starts_with(b"PK"));
        assert!(full
            .windows("word/media/fem_epure_".len())
            .any(|w| w == b"word/media/fem_epure_"));
        assert!(full
            .windows("Единичные эпюры".len())
            .any(|w| w == "Единичные эпюры".as_bytes()));
        assert!(!full
            .windows("Узловые перемещения грузовой системы".len())
            .any(|w| w == "Узловые перемещения грузовой системы".as_bytes()));
        let reactions_only = FemReportSections {
            geometry: false,
            loads: false,
            stability: false,
            reactions: true,
            actual_diagrams: false,
            unit_diagrams: false,
        };
        let selected = build_fem_word_report(&model, &input, &result, reactions_only).unwrap();
        assert!(selected
            .windows("Опорные реакции".len())
            .any(|w| w == "Опорные реакции".as_bytes()));
        assert!(!selected
            .windows("Геометрия рамы".len())
            .any(|w| w == "Геометрия рамы".as_bytes()));
        assert!(!selected
            .windows("word/media/".len())
            .any(|w| w == b"word/media/"));

        input.members[0].ea = 0.0;
        input.members[0].ei = 0.0;
        let analytical = input.solve(&model).unwrap();
        let report =
            build_fem_word_report(&model, &input, &analytical, FemReportSections::default())
                .unwrap();
        assert!(report
            .windows("Рама статически определима".len())
            .any(|w| w == "Рама статически определима".as_bytes()));
    }

    #[test]
    fn unified_report_shares_unit_systems_across_all_displacement_effects() {
        let mut model = model();
        model.rods[0].temperature = Some(crate::TemperatureLoad {
            upper_or_left: 30.0,
            lower_or_right: 10.0,
        });
        model.supports.push(SupportMotion {
            node: 0,
            direction: SupportDirection::Horizontal,
            normal_deg: 90.0,
            displacement: 0.1,
            unit_x_reaction: 0.0,
            unit_y_reaction: 0.0,
            unit_rotation_reaction: 0.0,
        });
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.target_node_id = "B".into();
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].fy = -1.0;
        input.members[0].ea = 1000.0;
        input.members[0].ei = 10.0;
        let fem = input.solve(&model).unwrap();
        let bytes = build_unified_word_report_with_rounding(
            &model,
            &input,
            &fem,
            Rigidity::Symbolic,
            ThermalExpansion::Symbolic,
            EffectsSelection {
                force: true,
                thermal: true,
                kinematic: true,
            },
            None,
        )
        .unwrap();
        assert_valid_docx_parts(&bytes);
        let mut archive = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        for heading in [
            "Грузовые эпюры на расчётной схеме",
            "Расчёт силовых перемещений",
            "Расчёт температурных перемещений",
            "Расчёт кинематических перемещений",
        ] {
            assert!(xml.contains(heading), "отсутствует раздел {heading}");
        }
        for direction in ["X", "Y", "φ"] {
            assert_eq!(
                xml.matches(&format!("Единичная система {direction}"))
                    .count(),
                1
            );
        }
        assert!(xml.contains("Горизонтальное перемещение"));
        assert!(xml.contains("Вертикальное перемещение"));
        assert!(xml.contains("Поворот точки"));
        assert!(!xml.contains("m:oMathPara"));
    }

    #[test]
    fn unified_report_includes_only_selected_unit_direction_for_axial_load() {
        let model = model();
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.target_node_id = "B".into();
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[1].fx = 1.0;
        input.units.y = false;
        input.units.rotation = false;
        input.members[0].ea = 1000.0;
        input.members[0].ei = 10.0;
        let fem = input.solve(&model).unwrap();
        let bytes = build_unified_word_report_with_rounding(
            &model,
            &input,
            &fem,
            Rigidity::Symbolic,
            ThermalExpansion::Symbolic,
            EffectsSelection {
                force: true,
                thermal: false,
                kinematic: false,
            },
            None,
        )
        .unwrap();
        assert_valid_docx_parts(&bytes);
        let mut archive = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(xml.contains("Единичная система X"));
        assert!(!xml.contains("Единичная система Y"));
        assert!(!xml.contains("Единичная система φ"));
        assert!(xml.contains("Горизонтальное перемещение"));
        assert!(!xml.contains("Вертикальное перемещение"));

        input.units.x = false;
        let load_only = input.solve(&model).unwrap();
        let bytes = build_unified_word_report_with_rounding(
            &model,
            &input,
            &load_only,
            Rigidity::Symbolic,
            ThermalExpansion::Symbolic,
            EffectsSelection {
                force: true,
                thermal: false,
                kinematic: false,
            },
            None,
        )
        .unwrap();
        assert_valid_docx_parts(&bytes);
        let mut archive = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(xml.contains("Грузовые эпюры на расчётной схеме"));
        assert!(!xml.contains("Единичная система X"));
        assert!(!xml.contains("Горизонтальное перемещение"));
    }

    #[test]
    fn statics_report_splits_hinged_beam_and_solves_support_reactions() {
        let mut model = model();
        model.nodes.push(Node {
            id: "C".into(),
            position: Point { x: 4.0, y: 0.0 },
        });
        model.rods[0].release_end_moment = true;
        let mut second = model.rods[0].clone();
        second.id = "BC".into();
        second.start_node = 1;
        second.end_node = 2;
        second.release_end_moment = false;
        model.rods.push(second);
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.nodes[0].support = SupportKind::Fixed;
        input.nodes[2].support = SupportKind::Roller;
        input.target_node_id = "C".into();
        input.units.rotation = false;
        input.members[0].point_loads.push(crate::fem::PointLoad {
            xi: 0.5,
            fx: 0.0,
            fy: -4.0,
            mz: 0.0,
        });
        input.members[1].point_loads.push(crate::fem::PointLoad {
            xi: 0.5,
            fx: 0.0,
            fy: -10.0,
            mz: 0.0,
        });
        let mut body = String::new();
        append_component_static_equations(&mut body, &model, &input).unwrap();
        for expected in ["Часть 1", "Часть 2", "H_By", "R_Ay", "R_Cn"] {
            assert!(body.contains(expected), "{expected} отсутствует");
        }
        assert!(body.contains("<w:t xml:space=\"preserve\">9</w:t>"));
        assert!(body.contains("<w:t xml:space=\"preserve\">14</w:t>"));
        assert!(body.contains("<w:t xml:space=\"preserve\">5</w:t>"));
        let fem = input.solve(&model).unwrap();
        assert!((fem.actual.reactions[0][1] - 9.0).abs() < 1e-8);
        assert!((fem.actual.reactions[0][2] - 14.0).abs() < 1e-8);
        assert!((fem.actual.reactions[2][1] - 5.0).abs() < 1e-8);
    }

    #[test]
    fn fem_report_omits_unloaded_case_but_keeps_zero_diagram_in_loaded_case() {
        let model = model();
        let mut input = FemProject::default();
        input.reconcile(&model);
        input.target_node_id = "B".into();
        input.nodes[0].support = SupportKind::Fixed;
        let empty = input.solve(&model).unwrap();
        let sections = FemReportSections {
            geometry: false,
            loads: false,
            stability: false,
            reactions: true,
            actual_diagrams: true,
            unit_diagrams: false,
        };
        let bytes = build_fem_word_report(&model, &input, &empty, sections).unwrap();
        assert!(!bytes
            .windows("Грузовая система: эпюра".len())
            .any(|w| w == "Грузовая система: эпюра".as_bytes()));
        input.nodes[1].fx = 1.0;
        let loaded = input.solve(&model).unwrap();
        let bytes = build_fem_word_report(&model, &input, &loaded, sections).unwrap();
        assert!(bytes
            .windows("Грузовая система: эпюра Q".len())
            .any(|w| w == "Грузовая система: эпюра Q".as_bytes()));
        assert!(bytes.windows("N(x)".len()).any(|w| w == "N(x)".as_bytes()));
    }
}

//! Проверочный проект для поэтажной схемы: два несущих участка и подвешенный пролёт.
//! cargo run --example floor_beam --no-default-features -- /путь/к/файлу.mohr.ron

use std::path::PathBuf;

use mohr_frame::{
    fem::{FemProject, PointLoad, SupportKind},
    project::{save_project_to_path, ProjectData},
    view_state::CanvasViewState,
    EffectsSelection, Node, Point, Rigidity, Rod, StructuralModel, ThermalExpansion,
};

fn main() {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("mohr-floor-beam.mohr.ron"));
    let mut model = StructuralModel::default();
    for (name, x) in [
        ("A", 0.0),
        ("B", 2.0),
        ("C", 4.0),
        ("D", 6.0),
        ("E", 8.0),
        ("F", 10.0),
    ] {
        model.nodes.push(Node {
            id: name.into(),
            position: Point { x, y: 0.0 },
        });
    }
    for index in 0..model.nodes.len() - 1 {
        model.rods.push(Rod::blank(
            format!("{}{}", model.nodes[index].id, model.nodes[index + 1].id),
            index,
            index + 1,
        ));
    }
    model.rods[1].release_end_moment = true;
    model.rods[2].release_end_moment = true;
    model.target_node = 1;

    let mut fem = FemProject::default();
    fem.reconcile(&model);
    fem.target_node_id = "B".into();
    for index in [0, 1, 4] {
        fem.nodes[index].support = SupportKind::Roller;
    }
    fem.nodes[5].support = SupportKind::Pin;
    fem.nodes[1].mz = 8.0;
    fem.members[2].point_loads.push(PointLoad {
        xi: 0.5,
        fy: -10.0,
        ..PointLoad::default()
    });
    fem.members[3].qy = -2.0;
    fem.members[4].qy = -2.0;
    let data = ProjectData {
        model,
        fem,
        rigidity: Rigidity::Symbolic,
        thermal_expansion: ThermalExpansion::Symbolic,
        effects: EffectsSelection::default(),
        show_values: true,
        view_state: CanvasViewState::default(),
        calculation_rounding: false,
        calculation_decimals: 2,
        force_method_request: None,
    };
    let saved = save_project_to_path(&path, &data).expect("сохранение проекта");
    println!("{}", saved.display());
}

use mb_physics::{Input, PlayerSim, WorldGrid};

fn floor() -> WorldGrid {
    let mut w = WorldGrid::new();
    w.fill((-50, 63, -50), (200, 63, 50));
    w
}

/// Settle a player on the floor at y = 64.
fn grounded(world: &WorldGrid, x: f64) -> PlayerSim {
    let mut p = PlayerSim::new([x, 64.0, 0.5]);
    for _ in 0..5 {
        p.tick(world, &Input::default());
    }
    p
}

#[test]
fn gravity_lands_on_floor() {
    let w = floor();
    let mut p = PlayerSim::new([0.5, 70.0, 0.5]);
    for _ in 0..60 {
        p.tick(&w, &Input::default());
    }
    assert!(p.on_ground);
    assert!((p.pos[1] - 64.0).abs() < 1e-6, "y={}", p.pos[1]);
}

#[test]
fn jump_apex_is_about_1_252_blocks() {
    let w = floor();
    let mut p = grounded(&w, 0.5);
    let base = p.pos[1];
    let mut apex = base;
    p.tick(
        &w,
        &Input {
            jump: true,
            ..Input::default()
        },
    );
    for _ in 0..30 {
        apex = apex.max(p.pos[1]);
        p.tick(&w, &Input::default());
    }
    assert!((apex - base - 1.2522).abs() < 0.01, "apex={}", apex - base);
}

#[test]
fn sprint_jump_covers_about_four_blocks() {
    let w = floor();
    let mut p = PlayerSim::new([0.5, 64.0, 0.5]);
    p.yaw_deg = -90.0; // face +X
    for _ in 0..30 {
        p.tick(&w, &Input::forward(true));
    }
    assert!(p.on_ground);
    let start_x = p.pos[0];
    p.tick(
        &w,
        &Input {
            jump: true,
            ..Input::forward(true)
        },
    );
    let mut airborne = 1;
    while !p.on_ground && airborne < 40 {
        p.tick(&w, &Input::forward(true));
        airborne += 1;
    }
    let dist = p.pos[0] - start_x;
    assert!((3.6..=4.6).contains(&dist), "distance={dist}");
}

#[test]
fn sprinting_is_faster_than_walking() {
    let w = floor();
    let speed = |sprint: bool| {
        let mut p = PlayerSim::new([0.5, 64.0, 0.5]);
        p.yaw_deg = -90.0;
        for _ in 0..40 {
            p.tick(&w, &Input::forward(sprint));
        }
        p.horizontal_speed()
    };
    assert!(speed(true) > speed(false) * 1.2);
}

#[test]
fn wall_blocks_horizontal_movement() {
    let mut w = floor();
    w.fill((5, 64, -5), (5, 66, 5));
    let mut p = PlayerSim::new([0.5, 64.0, 0.5]);
    p.yaw_deg = -90.0;
    for _ in 0..80 {
        p.tick(&w, &Input::forward(true));
    }
    assert!(p.collided_horizontally);
    assert!(p.pos[0] <= 5.0 - 0.3 + 1e-6, "x={}", p.pos[0]);
}

#[test]
fn walks_up_a_slab_without_jumping() {
    let mut w = floor();
    for x in 4..=30 {
        for z in -5..=5 {
            w.set_height(x, 64, z, 0.5);
        }
    }
    let mut p = PlayerSim::new([0.5, 64.0, 0.5]);
    p.yaw_deg = -90.0;
    for _ in 0..40 {
        p.tick(&w, &Input::forward(false));
    }
    assert!(p.pos[0] > 4.5, "x={}", p.pos[0]);
    assert!((p.pos[1] - 64.5).abs() < 1e-6, "y={}", p.pos[1]);
}

#[test]
fn full_block_cannot_be_stepped_but_can_be_jumped() {
    let mut w = floor();
    w.fill((4, 64, -5), (20, 64, 5));
    let mut walker = PlayerSim::new([0.5, 64.0, 0.5]);
    walker.yaw_deg = -90.0;
    for _ in 0..40 {
        walker.tick(&w, &Input::forward(false));
    }
    assert!(
        walker.pos[0] < 4.0,
        "walker passed a full block: x={}",
        walker.pos[0]
    );

    let mut jumper = PlayerSim::new([0.5, 64.0, 0.5]);
    jumper.yaw_deg = -90.0;
    for _ in 0..60 {
        jumper.tick(
            &w,
            &Input {
                jump: true,
                ..Input::forward(true)
            },
        );
    }
    assert!(
        jumper.pos[0] > 4.5 && jumper.pos[1] >= 64.99,
        "pos={:?}",
        jumper.pos
    );
}

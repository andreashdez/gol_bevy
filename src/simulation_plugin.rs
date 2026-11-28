// Bevy's `Instant` reads the browser clock on the web, where `std`'s panics.
use bevy::platform::time::Instant;
use std::time::Duration;

use crate::feedback::EditFeedback;
use crate::shared::{DiagnosticsOverlay, GridOverlay, RedrawRequested, Simulation, UpdateSet};
use bevy::{app::AppExit, prelude::*};

pub struct SimulationPlugin;

impl Plugin for SimulationPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<EditFeedback>().add_systems(
            Update,
            (
                advance_simulation.in_set(UpdateSet::Simulation),
                collect_redraw.in_set(UpdateSet::Redraw),
                apply_quit.in_set(UpdateSet::Quit),
            ),
        );
    }
}

/// Generations a single frame may run to catch up. Without a cap, a stalled
/// frame (window drag, debugger pause, slow step) leaves a backlog whose
/// catch-up frame is slower still, and the app never recovers.
const MAX_STEPS_PER_FRAME: u64 = 8;

/// Stepping time a max-speed or jumping frame may spend, leaving the rest of a
/// 60 Hz frame for input, UI, and rendering. At least one step runs however
/// long it takes. It does not shrink on faster displays: on a 120 Hz display,
/// half its frame halved the generations per second of a busy 1024 × 1024
/// board, while this still drew about 110 frames a second there.
const MAX_SPEED_FRAME_BUDGET: Duration = Duration::from_millis(8);

/// Bounds max speed on boards that step almost for free, such as empty or
/// settled ones, so that a frame does not spin through its whole budget. A
/// jump has its generation to stop at instead, and gets there sooner without.
const MAX_SPEED_STEPS_PER_FRAME: u64 = 1024;

fn advance_simulation(
    time: Res<Time>,
    mut sim: ResMut<Simulation>,
    mut feedback: ResMut<EditFeedback>,
) {
    let steps = run_due_steps(&mut sim, time.delta(), MAX_SPEED_FRAME_BUDGET);
    sim.rate.record(steps, time.delta());
    if let Some(settled) = sim.app.take_auto_paused() {
        feedback.show(format!("Paused · {settled}"));
    }
}

/// Returns how many generations ran.
fn run_due_steps(sim: &mut Simulation, delta: Duration, max_speed_budget: Duration) -> u64 {
    if !sim.app.is_running() {
        sim.accumulator = Duration::ZERO;
        return 0;
    }

    // A tree working off the main thread, on a long jump, a run past the chunk
    // budget, or hyperspeed, holds the board until it lands; the frame only
    // checks on it, and counts the generations it landed.
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(landed) = sim.app.on_tree() {
        sim.accumulator = Duration::ZERO;
        return landed;
    }
    let jumping = sim.app.jump_target().is_some();
    if jumping || sim.app.is_max_speed() {
        sim.accumulator = Duration::ZERO;
        let started = Instant::now();
        let mut steps = 0;
        loop {
            step(sim);
            // A generation that outgrew the chunks went to a tree instead.
            if sim.app.tree_working() {
                return steps;
            }
            steps += 1;
            if !jumping && steps == MAX_SPEED_STEPS_PER_FRAME {
                // Generations this cheap mean a settled or regular pattern.
                #[cfg(not(target_arch = "wasm32"))]
                sim.app.enter_hyperspeed();
                return steps;
            }
            // A step can pause the board by settling it, or by ending a jump.
            if started.elapsed() >= max_speed_budget || !sim.app.is_running() {
                return steps;
            }
        }
    }

    sim.accumulator += delta;
    let tick = Duration::from_millis(sim.app.tick_rate_ms());

    let mut steps = 0;
    while sim.app.is_running() && sim.accumulator >= tick {
        if steps == MAX_STEPS_PER_FRAME {
            // Drop the backlog rather than carry it into the next frame.
            sim.accumulator = Duration::ZERO;
            break;
        }
        step(sim);
        if sim.app.tree_working() {
            sim.accumulator = Duration::ZERO;
            break;
        }
        sim.accumulator -= tick;
        steps += 1;
    }
    steps
}

fn step(sim: &mut Simulation) {
    let started = Instant::now();
    sim.app.increment_epoch();
    let step_ms = started.elapsed().as_secs_f64() * 1000.0;
    update_step_timing(sim, step_ms);
}

fn update_step_timing(sim: &mut Simulation, step_ms: f64) {
    sim.step_samples = sim.step_samples.saturating_add(1);
    if sim.step_samples == 1 {
        sim.avg_step_ms = step_ms;
        return;
    }

    const EMA_ALPHA: f64 = 0.15;
    sim.avg_step_ms = sim.avg_step_ms * (1.0 - EMA_ALPHA) + step_ms * EMA_ALPHA;
}

fn collect_redraw(
    mut sim: ResMut<Simulation>,
    diagnostics: Res<DiagnosticsOverlay>,
    grid_overlay: Res<GridOverlay>,
    mut redraw_requested: ResMut<RedrawRequested>,
) {
    redraw_requested.0 =
        sim.app.take_redraw() || diagnostics.is_changed() || grid_overlay.is_changed();
}

fn apply_quit(mut sim: ResMut<Simulation>, mut app_exit: MessageWriter<AppExit>) {
    if sim.app.should_quit {
        app_exit.write(AppExit::Success);
        sim.app.should_quit = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_SPEED_STEPS_PER_FRAME, MAX_STEPS_PER_FRAME, run_due_steps as run};
    use crate::{app::App as GolApp, shared::Simulation};
    use std::time::Duration;

    fn running_simulation() -> Simulation {
        let mut app = GolApp::new(8, 8);
        app.set_tick_rate_ms(25);
        app.toggle_running();
        Simulation::new(app)
    }

    fn run_due_steps(sim: &mut Simulation, delta: Duration) -> u64 {
        run(sim, delta, Duration::ZERO)
    }

    #[test]
    fn a_board_out_of_room_stops_a_max_speed_run_and_says_why() {
        use crate::feedback::EditFeedback;
        use bevy::{ecs::system::RunSystemOnce, prelude::*};

        let mut sim = running_simulation();
        sim.app.set_unbounded().unwrap();
        // A blinker on a chunk's east edge reaches into the next chunk.
        for y in 1..=3 {
            sim.app.populate_board(63, y);
        }
        sim.app.set_chunk_budget(1);
        sim.app.set_tree_node_budget(1);
        sim.app.set_max_speed();
        let mut world = World::new();
        world.insert_resource(sim);
        world.init_resource::<Time>();
        world.init_resource::<EditFeedback>();
        // The first frame hands the generation to a tree, which can't hold it
        // either; a later frame finds that out.
        while world.resource::<Simulation>().app.is_running() {
            world.run_system_once(super::advance_simulation).unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }

        let sim = world.resource::<Simulation>();
        assert_eq!(sim.app.epoch, 0);
        assert_eq!(
            world.resource::<EditFeedback>().message,
            "Paused · the board reached its memory limit"
        );
    }

    #[test]
    fn steps_accumulate_across_frames() {
        let mut sim = running_simulation();
        run_due_steps(&mut sim, Duration::from_millis(60));
        assert_eq!(sim.app.epoch, 2);
        assert_eq!(sim.accumulator, Duration::from_millis(10));

        run_due_steps(&mut sim, Duration::from_millis(15));
        assert_eq!(sim.app.epoch, 3);
    }

    #[test]
    fn a_stalled_frame_runs_a_bounded_number_of_steps_and_drops_the_backlog() {
        let mut sim = running_simulation();
        run_due_steps(&mut sim, Duration::from_secs(10));
        assert_eq!(sim.app.epoch, MAX_STEPS_PER_FRAME as usize);
        assert_eq!(sim.accumulator, Duration::ZERO);

        // The next ordinary frame proceeds at the normal rate.
        run_due_steps(&mut sim, Duration::from_millis(30));
        assert_eq!(sim.app.epoch, MAX_STEPS_PER_FRAME as usize + 1);
    }

    #[test]
    fn a_paused_simulation_discards_elapsed_time() {
        let mut sim = running_simulation();
        sim.app.toggle_running();
        run_due_steps(&mut sim, Duration::from_millis(100));
        assert_eq!(sim.app.epoch, 0);
        assert_eq!(sim.accumulator, Duration::ZERO);

        sim.app.set_max_speed();
        assert_eq!(run_due_steps(&mut sim, Duration::from_millis(16)), 0);
        assert_eq!(sim.app.epoch, 0);
    }

    #[test]
    fn a_frame_stops_at_the_generation_that_settles_the_board() {
        let settling_simulation = || {
            let mut sim = running_simulation();
            sim.app.populate_board(3, 3);
            sim.app.set_pause_when_settled(true);
            sim
        };

        // A lone cell dies on the first generation, and the second repeats it.
        let mut sim = settling_simulation();
        assert_eq!(run_due_steps(&mut sim, Duration::from_secs(10)), 2);
        assert_eq!(sim.app.epoch, 2);
        assert!(!sim.app.is_running());

        let mut sim = settling_simulation();
        sim.app.set_max_speed();
        assert_eq!(run(&mut sim, Duration::ZERO, Duration::from_secs(60)), 2);
        assert_eq!(sim.app.epoch, 2);
        assert!(!sim.app.is_running());
    }

    #[test]
    fn max_speed_ignores_the_interval_and_always_makes_progress() {
        let mut sim = running_simulation();
        sim.app.set_max_speed();

        // Even with no budget left, every frame advances one generation.
        assert_eq!(run(&mut sim, Duration::ZERO, Duration::ZERO), 1);
        assert_eq!(sim.app.epoch, 1);

        // A generous budget on a cheap board runs up to the per-frame cap.
        let steps = run(&mut sim, Duration::ZERO, Duration::from_secs(60));
        assert_eq!(steps, MAX_SPEED_STEPS_PER_FRAME);
        assert_eq!(sim.app.epoch, 1 + MAX_SPEED_STEPS_PER_FRAME as usize);
    }

    #[test]
    fn a_jump_runs_past_the_max_speed_cap_and_says_where_it_stopped() {
        use crate::feedback::EditFeedback;
        use bevy::{ecs::system::RunSystemOnce, prelude::*};

        let mut sim = Simulation::new(GolApp::new(64, 64));
        // A glider comes back round this board every 256 generations, past what
        // settling looks back over, so every generation is stepped.
        for (x, y) in [(1, 0), (2, 1), (0, 2), (1, 2), (2, 2)] {
            sim.app.populate_board(x, y);
        }
        let target = 3 * MAX_SPEED_STEPS_PER_FRAME as usize;
        sim.app.jump_to(target).unwrap();
        assert_eq!(
            run(&mut sim, Duration::ZERO, Duration::from_secs(60)),
            target as u64
        );
        assert_eq!(sim.app.epoch, target);
        assert!(!sim.app.is_running());

        let mut world = World::new();
        world.insert_resource(sim);
        world.init_resource::<Time>();
        world.init_resource::<EditFeedback>();
        world.resource_mut::<Simulation>().app.jump_by(1).unwrap();
        world.run_system_once(super::advance_simulation).unwrap();
        assert_eq!(
            world.resource::<EditFeedback>().message,
            format!("Paused · reached generation {}", target + 1)
        );
    }

    #[test]
    fn a_long_jump_on_the_plane_leaves_the_frames_to_a_tree() {
        let mut sim = Simulation::new(GolApp::new(8, 8));
        sim.app.set_unbounded().unwrap();
        for (x, y) in [(1, 0), (2, 1), (0, 2), (1, 2), (2, 2)] {
            sim.app.populate_board(x, y);
        }
        let target = 3 * MAX_SPEED_STEPS_PER_FRAME as usize;
        sim.app.jump_to(target).unwrap();
        let mut landed = 0;
        while sim.app.is_running() {
            landed += run(&mut sim, Duration::ZERO, Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(1));
        }
        // Frames count the generations the tree landed, all on one frame.
        assert_eq!(landed, target as u64);
        assert_eq!(sim.app.epoch, target);
        assert_eq!(sim.app.board.live_cells_count(), 5);
        // Rows count upwards, so the glider flew a cell north-east every 4.
        assert!(sim.app.board.is_alive(1 + 768, 768));
    }

    #[test]
    fn a_capped_frame_at_max_speed_on_the_plane_turns_to_hyperspeed() {
        let mut sim = Simulation::new(GolApp::new(8, 8));
        sim.app.set_unbounded().unwrap();
        for (x, y) in [(1, 0), (2, 1), (0, 2), (1, 2), (2, 2)] {
            sim.app.populate_board(x, y);
        }
        sim.app.set_max_speed();
        sim.app.toggle_running();
        assert_eq!(
            run(&mut sim, Duration::ZERO, Duration::from_secs(60)),
            MAX_SPEED_STEPS_PER_FRAME
        );
        assert_eq!(sim.app.hyperspeed(), Some(10));

        let mut landed = MAX_SPEED_STEPS_PER_FRAME;
        for _ in 0..100_000 {
            if sim.app.epoch >= 1 << 30 {
                break;
            }
            landed += run(&mut sim, Duration::ZERO, Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(1));
        }
        let epoch = sim.app.epoch;
        assert!(epoch >= 1 << 30, "a glider's steps only grow");
        assert_eq!(landed, epoch as u64);
        assert!(sim.app.hyperspeed() > Some(10));
        assert_eq!(sim.app.board.live_cells_count(), 5);
        assert!(
            sim.app
                .board
                .is_alive(1 + epoch as i64 / 4, epoch as i64 / 4)
        );

        // Leaving ∞ ends it once the step under way lands.
        sim.app.set_tick_rate_ms(100);
        while sim.app.tree_working() {
            run(&mut sim, Duration::ZERO, Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(1));
        }
        run(&mut sim, Duration::ZERO, Duration::from_secs(60));
        assert_eq!(sim.app.hyperspeed(), None);
    }
}

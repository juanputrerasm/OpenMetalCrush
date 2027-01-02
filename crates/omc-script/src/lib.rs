//! The box an imported extension's `MAIN.JS` runs in (the extension format's section 6.1: openmtm2.github.io
//! `proposals/extension-format.md`).
//!
//! One crate for both games: OpenMetalCrush links it, and OpenMTM2 loads the same code as WebAssembly (`wasm`,
//! `tools/vendor-script-wasm.sh`), so a script gives the same numbers in each. It knows nothing of trucks or races: a
//! caller fills the block of numbers (`slot`), calls a stage and reads the block back.
//!
//! What keeps a script in: the bare language with no clock, no `import` and no host object; a memory limit; a stack
//! limit; and a budget of work for each call, counted by the engine and not by the clock, so a slow computer stops
//! what a fast one stops. A call that fails puts the block's results back as they were given.

use rquickjs::{function::This, qjs, CatchResultExt, CaughtError, Context, Ctx, Function, Module, Object, Persistent, promise::PromiseState, Runtime, TypedArray};
use std::cell::Cell;
use std::rc::Rc;

#[cfg(target_arch = "wasm32")]
mod wasm;

/// The block's places. What each stage may change is `Stage::results`.
pub mod slot {
    pub const WHEEL: usize = 0;
    pub const ON_GROUND: usize = 1;
    pub const DT: usize = 2;
    pub const SPEED: usize = 3;
    pub const FORWARD_SPEED: usize = 4;
    pub const ROAD_SPEED: usize = 5;
    pub const GEAR_RATIO: usize = 6;
    pub const THROTTLE: usize = 7;
    pub const RPM: usize = 8;
    pub const PREVIOUS_SPIN: usize = 9;
    pub const TIRE_RADIUS: usize = 10;
    pub const TRANSFER_RATIO: usize = 11;
    pub const MANUAL_GEARS: usize = 12;
    pub const HANDBRAKE: usize = 13;
    pub const BRAKE: usize = 14;
    pub const TORQUE_RPM: usize = 15;
    pub const TORQUE_SCALE: usize = 16;
    pub const DRIVE: usize = 17;
    pub const DRAG: usize = 18;
    pub const LIMIT: usize = 19;
    pub const FORCE: usize = 20;
    pub const SPIN: usize = 21;
    pub const GRIP_SCALE: usize = 22;
    /// What the truck is: 0 a monster truck, 1 a 4x4 Evolution one, 2 a CART car.
    pub const VEHICLE: usize = 23;
    /// Every hook of a truck: its place among the race's trucks, and whether its driver holds the extension key.
    pub const TRUCK: usize = 24;
    pub const ACTION: usize = 25;
    /// `setupTruck`: the weight, factors on the springs and dampers, and how many forward gears.
    pub const WEIGHT_LB: usize = 26;
    pub const SPRING_SCALE: usize = 27;
    pub const DAMPER_SCALE: usize = 28;
    pub const GEARS: usize = 29;
    /// The same two for the rear axle; those above are the front's.
    pub const SPRING_SCALE_REAR: usize = 85;
    pub const DAMPER_SCALE_REAR: usize = 86;
    /// `driveline`, with `DT` to `HANDBRAKE` and `WEIGHT_LB` above. `GEAR` to `DRIVING` and
    /// `TRANSFER` are results.
    pub const BRAKE_FRONT: usize = 30;
    pub const BRAKE_REAR: usize = 31;
    pub const SHIFT_REQUEST: usize = 32;
    pub const AUTO_OVERRIDE: usize = 33;
    pub const MASS_SLUG: usize = 34;
    pub const YAW_INERTIA: usize = 35;
    pub const GEAR: usize = 36;
    pub const ENGINE_RPM: usize = 37;
    pub const PITCH_MOMENT: usize = 38;
    pub const DRIVING: usize = 39;
    /// 4x4 Evolution's transfer case: 0 two-wheel drive, 1 4WD High, 2 4WD Low.
    pub const TRANSFER: usize = 84;
    /// Its four wheels, `WHEEL_SIZE` places each (`wheel`); `WHEEL_SPIN` and the two after it are results.
    pub const WHEELS: usize = 40;
    pub const WHEEL_SIZE: usize = 11;
    pub const WHEEL_ON_GROUND: usize = 0;
    pub const WHEEL_GRIP: usize = 1;
    pub const WHEEL_ROAD_SPEED: usize = 2;
    pub const WHEEL_SIDE_SPEED: usize = 3;
    pub const WHEEL_STEER_COS: usize = 4;
    pub const WHEEL_STEER_SIN: usize = 5;
    pub const WHEEL_HUB_X: usize = 6;
    pub const WHEEL_HUB_Z: usize = 7;
    pub const WHEEL_SPIN: usize = 8;
    pub const WHEEL_FORCE: usize = 9;
    pub const WHEEL_SIDE_FORCE: usize = 10;
    /// `startPlace`: which place, and where it is (results).
    pub const PLACE: usize = 90;
    pub const PLACE_X: usize = 91;
    pub const PLACE_Z: usize = 92;
    pub const PLACE_HEADING: usize = 93;
    /// The track's own places and the course behind the first of them, x, z and heading each.
    pub const GRID_COUNT: usize = 94;
    pub const TRAIL_COUNT: usize = 95;
    pub const GRID: usize = 96;
    pub const GRID_MOST: usize = 8;
    pub const TRAIL: usize = GRID + GRID_MOST * 3;
    pub const TRAIL_MOST: usize = 64;
    /// `effects`, with `DT` to `HANDBRAKE`, the brakes, `GEAR`, `ENGINE_RPM` and the wheels above (`WHEEL_SIDE_SPEED` is
    /// how far the tire slides sideways, 1 the most): the hardest hit since the last call in lb, whether the helicopter has it, and its hull.
    pub const HIT: usize = TRAIL + TRAIL_MOST * 3;
    pub const CARRIED: usize = 313;
    pub const HULL_BACK: usize = 314;
    pub const HULL_FRONT: usize = 315;
    pub const HULL_SIDE: usize = 316;
    pub const HULL_TOP: usize = 317;
    pub const HULL_BOTTOM: usize = 318;
    /// Its results: the game's own engine, `SOUND_SIZE` for each of the extension's sounds (the loop's volume and rate,
    /// then the same of one to play once) and how many puffs.
    pub const ENGINE_VOLUME: usize = 319;
    pub const PUFF_COUNT: usize = 320;
    pub const SOUNDS: usize = 321;
    pub const SOUNDS_MOST: usize = 8;
    pub const SOUND_SIZE: usize = 4;
    /// `contact`, with `TRUCK`, `VEHICLE`, `SPEED` and `ACTION` for the first truck. `BOUNCE` to `WEIGHT_B` are results.
    pub const KIND: usize = SOUNDS + SOUNDS_MOST * SOUND_SIZE;
    pub const CLOSING: usize = 354;
    pub const DEPTH: usize = 355;
    pub const OTHER: usize = 356;
    pub const OTHER_VEHICLE: usize = 357;
    pub const OTHER_SPEED: usize = 358;
    pub const OTHER_ACTION: usize = 359;
    pub const BOUNCE: usize = 360;
    pub const STRENGTH: usize = 361;
    pub const PUSH: usize = 362;
    pub const WEIGHT_A: usize = 363;
    pub const WEIGHT_B: usize = 364;
    /// `effects`: its puffs, `PUFF_SIZE` each: place, speed, colour (three each), size, growth, life, opacity, rise, drag.
    pub const PUFFS: usize = 365;
    pub const PUFFS_MOST: usize = 48;
    pub const PUFF_SIZE: usize = 16;
    /// `hud`, given what `effects` is: its shapes, `SHAPE_SIZE` each: the kind (a rectangle, a line, a circle, a text), the
    /// side and level of the screen it is measured from (0 to 2), its four numbers, its size (a line's or ring's width, a
    /// text's height), colour, opacity, and a text's align (0 to 2), first letter and count.
    pub const SHAPE_COUNT: usize = PUFFS + PUFFS_MOST * PUFF_SIZE;
    pub const LETTER_COUNT: usize = SHAPE_COUNT + 1;
    pub const SHAPES: usize = LETTER_COUNT + 1;
    pub const SHAPES_MOST: usize = 96;
    pub const SHAPE_SIZE: usize = 16;
    /// The texts' letters, as UTF-16.
    pub const LETTERS: usize = SHAPES + SHAPES_MOST * SHAPE_SIZE;
    pub const LETTERS_MOST: usize = 512;
    pub const ATTITUDE_ROLL_ACCEL: usize = 87;
    pub const ATTITUDE_PITCH_ACCEL: usize = 88;
    pub const ATTITUDE_YAW_ACCEL: usize = 89;
    /// Read-only attitude inputs, appended to preserve API 1 offsets.
    pub const ATTITUDE: usize = LETTERS + LETTERS_MOST;
    /// Optional read-only geometry appended after the original API 2 attitude block:
    /// body CG (x/y/z), then four actual hub heights in body feet.
    pub const ATTITUDE_GEOMETRY: usize = ATTITUDE + 12;
    pub const COUNT: usize = ATTITUDE_GEOMETRY + 7;
}

/// The moments the author's functions are called at. The numbers are the WebAssembly build's too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    BeforeDrive = 0,
    AfterDrive = 1,
    SetupTruck = 2,
    Driveline = 3,
    StartPlace = 4,
    Effects = 5,
    Contact = 6,
    Hud = 7,
    Attitude = 8,
}

impl Stage {
    /// The results the author may change at this moment.
    fn results(self) -> &'static [std::ops::RangeInclusive<usize>] {
        const fn wheel(i: usize) -> std::ops::RangeInclusive<usize> {
            let at = slot::WHEELS + i * slot::WHEEL_SIZE;
            at + slot::WHEEL_SPIN..=at + slot::WHEEL_SIDE_FORCE
        }
        match self {
            Stage::BeforeDrive => &[slot::BRAKE..=slot::TORQUE_SCALE],
            Stage::AfterDrive => &[slot::FORCE..=slot::GRIP_SCALE],
            Stage::SetupTruck => &[slot::WEIGHT_LB..=slot::GEARS, slot::SPRING_SCALE_REAR..=slot::DAMPER_SCALE_REAR],
            Stage::Driveline => const { &[slot::GEAR..=slot::DRIVING, slot::TRANSFER..=slot::TRANSFER, wheel(0), wheel(1), wheel(2), wheel(3)] },
            Stage::StartPlace => &[slot::PLACE_X..=slot::PLACE_HEADING],
            Stage::Effects => &[slot::ENGINE_VOLUME..=slot::KIND - 1],
            Stage::Contact => &[slot::BOUNCE..=slot::WEIGHT_B],
            // Its shapes are looked at as the puffs are.
            Stage::Hud => &[],
            Stage::Attitude => &[slot::ATTITUDE_ROLL_ACCEL..=slot::ATTITUDE_YAW_ACCEL],
        }
    }

    /// The stage with this number, as the WebAssembly build is asked for one.
    pub fn from_number(n: i32) -> Option<Stage> {
        [Stage::BeforeDrive, Stage::AfterDrive, Stage::SetupTruck, Stage::Driveline, Stage::StartPlace, Stage::Effects, Stage::Contact, Stage::Hud, Stage::Attitude].into_iter().find(|s| *s as i32 == n)
    }
}

const MEMORY_LIMIT: usize = 32 << 20;
const STACK_LIMIT: usize = 256 << 10;
/// The engine asks once for every 10,000 branches; a wheel hook takes a small part of the first.
const CALL_BUDGET: i64 = 200;
/// A result past this is no force, spin or speed of a truck: counted as an error like one that is not a number.
const LARGEST: f64 = 1e9;
/// An error's text, for the player.
const MESSAGE_CHARS: usize = 160;

/// One extension's running code.
pub struct Script {
    call: Persistent<Function<'static>>,
    settings: Persistent<Function<'static>>,
    vehicle: Persistent<Function<'static>>,
    block: *mut f64,
    hooks: u16,
    budget: Rc<Cell<i64>>,
    ctx: Context,
    // Dropped last: everything above lives in it.
    _runtime: Runtime,
}

// SAFETY: the runtime, its one context, the handles into it and the budget it shares with its interrupt handler are all
// owned here and never handed out, so they move to another thread together and only one thread uses them at a time.
// `with` tells the engine where the current thread's stack is on every entry.
unsafe impl Send for Script {}

/// Enter the engine from whatever thread this is, with a fresh budget.
fn with<R>(ctx: &Context, budget: &Cell<i64>, f: impl FnOnce(&Ctx<'_>) -> Result<R, String>) -> Result<R, String> {
    budget.set(CALL_BUDGET);
    ctx.with(|c| {
        // SAFETY: the context is alive for the length of this closure.
        unsafe { qjs::JS_UpdateStackTop(qjs::JS_GetRuntime(c.as_raw().as_ptr())) };
        let done = f(&c);
        if budget.get() < 0 { Err("it did not finish in the time it has".into()) } else { done }
    })
}

/// What went wrong, in one line: the author's own message and its line in MAIN.JS.
fn explain(e: CaughtError<'_>) -> String {
    let (text, stack) = match e {
        CaughtError::Exception(x) => (x.message().unwrap_or_default(), x.stack().unwrap_or_default()),
        CaughtError::Value(v) => (v.get::<rquickjs::Coerced<String>>().map(|s| s.0).unwrap_or_default(), String::new()),
        CaughtError::Error(e) => (e.to_string(), String::new()),
    };
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MESSAGE_CHARS).collect();
    let text = if text.is_empty() || text == "null" { "unknown error".into() } else { text };
    let line: String = stack.split("MAIN.JS:").nth(1).unwrap_or_default().chars().take_while(char::is_ascii_digit).collect();
    if line.is_empty() { text } else { format!("{text} (MAIN.JS, line {line})") }
}

impl Script {
    /// Start `source`, an extension's MAIN.JS. `seed` starts its `Math.random`.
    pub fn new(source: &str, seed: u32) -> Result<Script, String> {
        let runtime = Runtime::new().map_err(|e| e.to_string())?;
        runtime.set_memory_limit(MEMORY_LIMIT);
        runtime.set_max_stack_size(STACK_LIMIT);
        let budget = Rc::new(Cell::new(CALL_BUDGET));
        let left = budget.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            left.set(left.get() - 1);
            left.get() < 0
        })));
        let ctx = Context::full(&runtime).map_err(|e| e.to_string())?;
        let (call, settings, vehicle, block, hooks) = with(&ctx, &budget, |c| {
            let array = TypedArray::<f64>::new(c.clone(), vec![0.0; slot::COUNT]).catch(c).map_err(explain)?;
            // The array is the prelude's and is never given to the author, so its memory stays where it is.
            let block = array.arraybuffer().catch(c).map_err(explain)?.as_raw().ok_or("no memory")?.as_ptr() as *mut u8 as *mut f64;
            let make: Function = c.eval(include_str!("prelude.js")).catch(c).map_err(explain)?;
            let api: Object = make.call((array, seed)).catch(c).map_err(explain)?;
            let (module, done) = Module::declare(c.clone(), "MAIN.JS", source).catch(c).map_err(explain)?.eval().catch(c).map_err(explain)?;
            // Not waited for: a module that awaits at its top would need work done between calls, which there is none of.
            match done.state() {
                PromiseState::Resolved => {}
                PromiseState::Rejected => {
                    done.result::<()>().unwrap_or(Ok(())).catch(c).map_err(explain)?;
                    return Err("unknown error".into());
                }
                PromiseState::Pending => return Err("MAIN.JS must not wait at its top level".into()),
            }
            let exported: rquickjs::Value = module.get("default").catch(c).map_err(|_| "MAIN.JS has no default export".to_string())?;
            let take: Function = api.get("use").catch(c).map_err(explain)?;
            let hooks: u16 = take.call((exported,)).catch(c).map_err(explain)?;
            let call: Function = api.get("call").catch(c).map_err(explain)?;
            let settings: Function = api.get("settings").catch(c).map_err(explain)?;
            let vehicle: Function = api.get("vehicle").catch(c).map_err(explain)?;
            Ok((Persistent::save(c, call), Persistent::save(c, settings), Persistent::save(c, vehicle), block, hooks))
        })?;
        Ok(Script { call, settings, vehicle, block, hooks, budget, ctx, _runtime: runtime })
    }

    /// What the script knows of its settings and sounds from now on, as JSON: `game`, the object `game.settings` is;
    /// `trucks`, one by the truck's index for `truck.settings`, null for a truck on the general ones; and `sounds`, the
    /// names in the order of their places in the block; and `files`, the trucks' .TRK files by index. The values are already checked and brought into range.
    pub fn set_settings(&mut self, json: &str) -> Result<(), String> {
        with(&self.ctx, &self.budget, |c| {
            let f = self.settings.clone().restore(c).map_err(|e| e.to_string())?;
            f.call::<_, ()>((json,)).catch(c).map_err(explain)
        })
    }

    /// What does not change of truck `index` in a race, as JSON: `springs` and `dampers`, front and rear, as `setupTruck`
    /// finds them, and `evo`, a 4x4 Evolution vehicle's own figures, left out for any other.
    pub fn set_vehicle(&mut self, index: usize, json: &str) -> Result<(), String> {
        with(&self.ctx, &self.budget, |c| {
            let f = self.vehicle.clone().restore(c).map_err(|e| e.to_string())?;
            f.call::<_, ()>((index as i32, json)).catch(c).map_err(explain)
        })
    }

    /// Whether it has this hook.
    pub fn has(&self, stage: Stage) -> bool {
        self.hooks & (1 << stage as u16) != 0
    }

    /// The numbers it shares with the caller (`slot`).
    pub fn block(&mut self) -> &mut [f64; slot::COUNT] {
        // SAFETY: `slot::COUNT` floats made in `new`, alive as long as the prelude that holds them, and no script runs
        // while the borrow of `self` lasts.
        unsafe { &mut *self.block.cast() }
    }

    /// Call one hook on what the block holds. On an error the block's results are as they were given, and the caller
    /// should not call this script again.
    pub fn call(&mut self, stage: Stage) -> Result<(), String> {
        // The puffs and the shapes come after everything else and are not read when a call fails, so they are not kept.
        let given: [f64; slot::PUFFS] = std::array::from_fn(|i| self.block()[i]);
        let done = with(&self.ctx, &self.budget, |c| {
            let f = self.call.clone().restore(c).map_err(|e| e.to_string())?;
            f.call::<_, ()>((This(()), stage as i32)).catch(c).map_err(explain)
        })
        .and_then(|()| {
            let block = self.block();
            let drawn = match stage {
                Stage::Effects => slot::PUFFS..slot::PUFFS + block[slot::PUFF_COUNT].clamp(0.0, slot::PUFFS_MOST as f64) as usize * slot::PUFF_SIZE,
                Stage::Hud => slot::SHAPES..slot::SHAPES + block[slot::SHAPE_COUNT].clamp(0.0, slot::SHAPES_MOST as f64) as usize * slot::SHAPE_SIZE,
                _ => 0..0,
            };
            // `abs() <= LARGEST` is false for NaN too.
            if stage.results().iter().cloned().flatten().chain(drawn).all(|i| block[i].abs() <= LARGEST) { Ok(()) } else { Err("it gave a number that cannot be used".into()) }
        });
        if done.is_err() {
            self.block()[..slot::PUFFS].copy_from_slice(&given);
        }
        done
    }
}

#[cfg(test)]
mod tests;

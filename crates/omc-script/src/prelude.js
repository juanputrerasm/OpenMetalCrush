// The host's side of the box (lib.rs). Numbers cross in one block of 64-bit floats, B; the author's functions see plain
// objects, made once and filled for each call. The block's places are lib.rs `slot`.
(function (B, seed) {
  // Nothing that tells the time: two machines must get the same results.
  for (const name of ["Date", "performance"]) delete globalThis[name];
  let state = seed >>> 0;
  Math.random = () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const parse = JSON.parse;
  const wheel = {}, truck = {}, game = { settings: {}, dt: 0 };
  const wheels = [0, 1, 2, 3].map((i) => ({ index: i, front: i < 2 }));
  const place = { index: 0, x: 0, z: 0, heading: 0, grid: [], trail: [] };
  // What the author keeps with each truck, `truck.data`.
  const kept = [];
  // Its settings for the trucks that have their own, `truck.settings`, by the truck's index; and its sounds' names.
  let own = [], sounds = new Map(), files = [];
  // What does not change of each truck in a race (`vehicle`).
  const vehicles = [], NOTHING = {};
  const VEHICLES = ["mtm", "evo", "cpr"];
  let ext = null, before = null, after = null, setup = null, line = null, start = null, show = null, touch = null, paint = null, attitude = null;
  // The format's draft functions, which no version runs yet: code that counts on one is refused, not run without it.
  const later = ["start", "tick", "beforeTruckStep", "drive", "held", "touch", "finish", "view", "netState", "applyNet"];
  const hook = (name) => {
    const f = ext[name];
    if (f === undefined || f === null) return null;
    if (typeof f !== "function") throw new TypeError(`${name} is not a function`);
    return f;
  };
  /** What every function of a truck is told of it. */
  const known = () => {
    const i = B[24];
    truck.index = i; truck.data = kept[i] ??= {}; truck.settings = own[i] ?? game.settings; truck.vehicle = VEHICLES[B[23]]; truck.action = B[25] !== 0;
    truck.tireRadius = B[10]; truck.manualGears = B[12] !== 0;
    truck.file = files[i] ?? ""; truck.evo = (vehicles[i] ?? NOTHING).evo ?? null;
  };
  /** `count` places from `at` on, x, z and heading each, as an array of objects used again. */
  const places = (list, at, count) => {
    list.length = count;
    for (let i = 0, k = at; i < count; i++, k += 3) {
      const p = list[i] ??= {};
      p.x = B[k]; p.z = B[k + 1]; p.heading = B[k + 2];
    }
  };
  const SOUNDS = 321, PUFFS = 365, PUFFS_MOST = 48;
  /** Where a sound's four numbers are. */
  const soundAt = (name) => {
    const i = sounds.get(name);
    if (i === undefined) throw new Error(`the extension has no sound "${name}"`);
    return SOUNDS + i * 4;
  };
  const hull = {};
  /** What `effects` may do with a truck: kept off the object the other functions are given. */
  const shown = Object.setPrototypeOf({
    sound(name, volume = 1, rate = 1) { const k = soundAt(name); B[k] = volume; B[k + 1] = rate; },
    play(name, volume = 1, rate = 1) { const k = soundAt(name); B[k + 2] = volume; B[k + 3] = rate; },
    puff({ x = 0, y = 0, z = 0, vx = 0, vy = 0, vz = 0, color = [1, 1, 1], size = 1, grow = 1, life = 1, opacity = 1, rise = 0, drag = 0 } = {}) {
      const n = B[320];
      if (n >= PUFFS_MOST) return;
      const k = PUFFS + n * 16;
      B[k] = x; B[k + 1] = y; B[k + 2] = z; B[k + 3] = vx; B[k + 4] = vy; B[k + 5] = vz;
      B[k + 6] = color[0]; B[k + 7] = color[1]; B[k + 8] = color[2];
      B[k + 9] = size; B[k + 10] = grow; B[k + 11] = life; B[k + 12] = opacity; B[k + 13] = rise; B[k + 14] = drag;
      B[320] = n + 1;
    },
  }, truck);
  const SHAPE_COUNT = 1133, LETTER_COUNT = 1134, SHAPES = 1135, SHAPES_MOST = 96, LETTERS = SHAPES + SHAPES_MOST * 16, LETTERS_MOST = 512, TEXT_MOST = 64;
  const SIDES = ["left", "center", "right"], LEVELS = ["top", "middle", "bottom"];
  /** One of `names` by its place; the author's mistake otherwise. */
  const placeOf = (names, name) => {
    const i = names.indexOf(name);
    if (i < 0) throw new Error(`"${name}" is not one of ${names.join(", ")}`);
    return i;
  };
  /** A shape's numbers, measured from the point of the screen its panel hangs from. */
  const shape = (kind, panel, a, b, c, d, size, { color = [1, 1, 1], opacity = 1 }) => {
    const n = B[SHAPE_COUNT];
    if (n >= SHAPES_MOST) return -1;
    const k = SHAPES + n * 16;
    B[k] = kind; B[k + 1] = panel.side; B[k + 2] = panel.level; B[k + 3] = a; B[k + 4] = b; B[k + 5] = c; B[k + 6] = d; B[k + 7] = size;
    B[k + 8] = color[0]; B[k + 9] = color[1]; B[k + 10] = color[2]; B[k + 11] = opacity; B[k + 12] = B[k + 13] = B[k + 14] = 0;
    B[SHAPE_COUNT] = n + 1;
    return k;
  };
  /** What `hud` draws with: a panel hung from a side, a corner or the middle of the screen, 480 high. */
  const screen = {
    panel({ side = "left", level = "top", x = 0, y = 0, width = 0, height = 0 } = {}) {
      const at = { side: placeOf(SIDES, side), level: placeOf(LEVELS, level) };
      const left = at.side === 0 ? x : at.side === 1 ? x - width / 2 : -x - width, top = at.level === 0 ? y : at.level === 1 ? y - height / 2 : -y - height;
      return {
        rect(x, y, width, height, look = {}) { shape(0, at, left + x, top + y, width, height, 0, look); },
        line(x1, y1, x2, y2, look = {}) { shape(1, at, left + x1, top + y1, left + x2, top + y2, look.width ?? 1, look); },
        circle(x, y, radius, look = {}) { shape(2, at, left + x, top + y, radius, 0, look.width ?? 0, look); },
        text(text, x, y, look = {}) {
          const letters = String(text).slice(0, TEXT_MOST), from = B[LETTER_COUNT];
          if (!letters || from + letters.length > LETTERS_MOST) return;
          const align = placeOf(SIDES, look.align ?? "left"), k = shape(3, at, left + x, top + y, 0, 0, look.size ?? 12, look);
          if (k < 0) return;
          B[k + 12] = align; B[k + 13] = from; B[k + 14] = letters.length;
          for (let i = 0; i < letters.length; i++) B[LETTERS + from + i] = letters.charCodeAt(i);
          B[LETTER_COUNT] = from + letters.length;
        },
      };
    },
  };
  /** The truck as it stands after the steps of a picture, for `effects` and `hud`. */
  function seen() {
    game.dt = B[2];
    truck.speed = B[3]; truck.forwardSpeed = B[4]; truck.throttle = B[7]; truck.handbrake = B[13] !== 0;
    truck.brakeFront = B[30]; truck.brakeRear = B[31]; truck.gear = B[36] - 3; truck.rpm = B[37];
    truck.hit = B[312]; truck.carried = B[313] !== 0;
    hull.back = B[314]; hull.front = B[315]; hull.side = B[316]; hull.top = B[317]; hull.bottom = B[318]; truck.hull = hull;
    for (let i = 0, k = 40; i < 4; i++, k += 11) {
      const w = wheels[i];
      w.onGround = B[k] !== 0; w.slide = B[k + 3]; w.x = B[k + 6]; w.z = B[k + 7]; w.spin = B[k + 8];
    }
    truck.wheels = wheels;
  }
  function hud() {
    seen();
    B[SHAPE_COUNT] = B[LETTER_COUNT] = 0;
    paint.call(ext, screen, truck, game);
  }
  function effects() {
    seen();
    shown.engineVolume = 1;
    B[320] = 0;
    B.fill(0, SOUNDS, SOUNDS + 32);
    show.call(ext, shown, game);
    B[319] = shown.engineVolume;
  }
  const met = [{}, {}], hit = { kind: "", speed: 0, depth: 0, trucks: met, bounce: 0, strength: 1, push: 1 };
  const KINDS = ["hull", "wheels", "wheelOnHull"];
  function contact() {
    for (let i = 0; i < 2; i++) {
      const t = met[i], at = B[i ? 356 : 24];
      t.index = at; t.data = kept[at] ??= {}; t.settings = own[at] ?? game.settings; t.vehicle = VEHICLES[B[i ? 357 : 23]];
      t.speed = B[i ? 358 : 3]; t.action = B[i ? 359 : 25] !== 0; t.weight = B[363 + i];
    }
    game.dt = B[2];
    hit.kind = KINDS[B[353]]; hit.speed = B[354]; hit.depth = B[355]; hit.bounce = B[360]; hit.strength = B[361]; hit.push = B[362];
    touch.call(ext, hit, game);
    B[360] = hit.bounce; B[361] = hit.strength; B[362] = hit.push; B[363] = met[0].weight; B[364] = met[1].weight;
  }
  /** 4x4 Evolution's transfer case. */
  const TRANSFERS = ["2wd", "4high", "4low"];
  function driveline() {
    game.dt = B[2];
    truck.speed = B[3]; truck.forwardSpeed = B[4]; truck.throttle = B[7]; truck.handbrake = B[13] !== 0; truck.weight = B[26];
    truck.brakeFront = B[30]; truck.brakeRear = B[31]; truck.shift = B[32]; truck.shiftInAuto = B[33] !== 0;
    truck.mass = B[34]; truck.yawInertia = B[35];
    // Gears for people: -2 park, -1 reverse, 0 neutral, then 1 and up.
    truck.gear = B[36] - 3; truck.rpm = B[37]; truck.transfer = TRANSFERS[B[84]]; truck.pitchMoment = 0; truck.driving = false;
    for (let i = 0, k = 40; i < 4; i++, k += 11) {
      const w = wheels[i];
      w.onGround = B[k] !== 0; w.grip = B[k + 1]; w.roadSpeed = B[k + 2]; w.sideSpeed = B[k + 3];
      w.steerCos = B[k + 4]; w.steerSin = B[k + 5]; w.x = B[k + 6]; w.z = B[k + 7]; w.spin = B[k + 8]; w.force = 0; w.sideForce = 0;
    }
    truck.wheels = wheels;
    line.call(ext, truck, game);
    B[36] = truck.gear + 3; B[37] = truck.rpm; B[38] = truck.pitchMoment; B[39] = truck.driving ? 1 : 0; B[84] = placeOf(TRANSFERS, truck.transfer);
    for (let i = 0, k = 48; i < 4; i++, k += 11) { const w = wheels[i]; B[k] = w.spin; B[k + 1] = w.force; B[k + 2] = w.sideForce; }
  }
  // API 2: bounded angular acceleration on a stock truck, before its normal step.
  const ATTITUDE = LETTERS + LETTERS_MOST;
  const controls = {}, rates = [0, 0, 0], acceleration = [0, 0, 0], cg = [0,0,0];
  function attitudeAssist() {
    seen();
    truck.pitch = B[ATTITUDE]; truck.roll = B[ATTITUDE + 1]; truck.upright = B[ATTITUDE + 2];
    for (let i = 0; i < 3; i++) { rates[i] = B[ATTITUDE + 3 + i]; acceleration[i] = 0; }
    truck.rates = rates; truck.angularAcceleration = acceleration;
    truck.hullContact = B[ATTITUDE + 6] !== 0;
    controls.key = B[ATTITUDE + 7] !== 0;
    controls.stickX = B[ATTITUDE + 8]; controls.stickY = B[ATTITUDE + 9];
    controls.keyX = B[ATTITUDE + 10]; controls.keyY = B[ATTITUDE + 11];
    truck.attitudeInput = controls;
    // Optional appended geometry; the old API 2 offsets above are unchanged.
    for (let i=0;i<3;i++) cg[i]=B[ATTITUDE+12+i];
    truck.centerOfGravity=cg;
    for (let i=0;i<4;i++) truck.wheels[i].y=B[ATTITUDE+15+i];
    attitude.call(ext, truck, game);
    for (let i = 0; i < 3; i++) B[87+i] = truck.angularAcceleration[i];
  }
  return {
    // Which functions it has, a bit for each stage: 1 beforeDrive, 2 afterDrive, 4 setupTruck, 8 driveline, 16 startPlace,
    // 32 effects, 64 contact, 128 hud.
    use(exported) {
      if (typeof exported !== "object" || exported === null) throw new TypeError("MAIN.JS has no default export");
      ext = exported;
      for (const name of later) if (typeof ext[name] === "function") throw new TypeError(`this version of the game cannot run ${name}`);
      before = hook("beforeDrive");
      after = hook("afterDrive");
      setup = hook("setupTruck");
      line = hook("driveline");
      start = hook("startPlace");
      show = hook("effects");
      touch = hook("contact");
      paint = hook("hud");
      attitude = hook("attitudeAssist");
      return (before ? 1 : 0) + (after ? 2 : 0) + (setup ? 4 : 0) + (line ? 8 : 0) + (start ? 16 : 0) + (show ? 32 : 0) + (touch ? 64 : 0) + (paint ? 128 : 0) + (attitude ? 256 : 0);
    },
    settings(json) {
      const given = parse(json);
      game.settings = given.game ?? {}; own = given.trucks ?? [];
      sounds = new Map((given.sounds ?? []).map((name, i) => [name, i])); files = given.files ?? [];
    },
    vehicle(index, json) { vehicles[index] = parse(json); },
    call(stage) {
      if (stage === 4) {
        place.index = B[90]; place.x = B[91]; place.z = B[92]; place.heading = B[93];
        places(place.grid, 96, B[94]); places(place.trail, 120, B[95]);
        start.call(ext, place, game);
        B[91] = place.x; B[92] = place.z; B[93] = place.heading;
        return;
      }
      if (stage === 6) return contact();
      known();
      if (stage === 5) return effects();
      if (stage === 7) return hud();
      if (stage === 8) return attitudeAssist();
      if (stage === 2) {
        const { springs = [0, 0], dampers = [0, 0] } = vehicles[B[24]] ?? NOTHING;
        truck.weight = B[26]; truck.springScale = truck.damperScale = 1; truck.gears = B[29]; truck.springs = [...springs]; truck.dampers = [...dampers];
        setup.call(ext, truck, game);
        B[26] = truck.weight; B[29] = truck.gears;
        // One factor for both axles, or the front's and the rear's.
        for (const [k, scale] of [[27, truck.springScale], [28, truck.damperScale]]) {
          const each = Array.isArray(scale) ? scale : [scale, scale];
          B[k] = each[0]; B[k + 58] = each[1];
        }
        return;
      }
      if (stage === 3) return driveline();
      wheel.index = B[0]; wheel.front = B[0] < 2; wheel.onGround = B[1] !== 0; game.dt = B[2];
      truck.speed = B[3]; truck.forwardSpeed = B[4]; wheel.roadSpeed = B[5]; truck.gearRatio = B[6]; truck.throttle = B[7];
      truck.rpm = B[8]; wheel.previousSpin = B[9]; truck.tireRadius = B[10]; truck.transferRatio = B[11];
      truck.manualGears = B[12] !== 0; truck.handbrake = B[13] !== 0;
      wheel.brake = B[14]; wheel.torqueRpm = B[15]; wheel.torqueScale = B[16];
      if (stage === 0) {
        wheel.drive = wheel.drag = wheel.limit = wheel.force = wheel.spin = 0; wheel.gripScale = 1;
        if (before === null) return;
        before.call(ext, wheel, truck, game);
        B[14] = wheel.brake; B[15] = wheel.torqueRpm; B[16] = wheel.torqueScale;
      } else if (after !== null) {
        wheel.drive = B[17]; wheel.drag = B[18]; wheel.limit = B[19]; wheel.force = B[20]; wheel.spin = B[21]; wheel.gripScale = B[22];
        after.call(ext, wheel, truck, game);
        B[20] = wheel.force; B[21] = wheel.spin; B[22] = wheel.gripScale;
      }
    },
  };
})

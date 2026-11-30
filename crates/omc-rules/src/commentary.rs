//! The announcer, ported from OpenMTM2 `src/game/commentary.js` (MONSTER_EXE_ANALYSIS.md 12, "Commentary
//! (Trucksfx.c)"). A phrase is a short script of voice clips: plain `name.wav` tokens, and driver names `(<<n>>`,
//! `*<<n>>` and `)<<n>>`, the nth driver's name clip in its rising, flat or falling voice (the three "Wave File" names
//! of the truck's .TRK). The lines are the commentary's part of the game's message table, kept here as their English
//! text (the JS's `msg` tags), which a `.LOC` or a language can reword.
//!
//! - The phrase tables: each group's phrases as the EXE lists them, `camera` on the lines said only when the truck the
//!   camera follows is in the event, `when` on the two with a rule of their own, `of` on the one that names the
//!   event's second truck as its first.
//! - The groups: each queued group's priority (lower first), the silence it needs, its life.
//! - `CommentaryQueue`: the game's queue (0x4213a0): one phrase a frame, the ready one with the lowest priority.
//! - `PhrasePicker`: each group's shuffle bag (RANDGEN, 0x421ef0); a line drawn that may not be said is used up.
//! - Community Patch 3's announcer (docs/CP3_EXE_ANALYSIS.md 4): larger bags, new calls and shorter pauses;
//!   `commentary_tables(cp3)` gives the tables a race uses.
//!
//! Pure: no IO, builds for wasm32.

use std::collections::HashMap;

/// A source of `[0, 1)` draws.
pub type Rand = Box<dyn FnMut() -> f64 + Send>;

/// A phrase's own rule (`when`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// The truck passed had the lead.
    PassedLeader,
    /// Past three quarters of the lap, not a Summit Rumble.
    NearFinish,
}

/// One line: its clips, its text, and when it may be said.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Phrase {
    pub script: &'static str,
    pub text: &'static str,
    /// Said only with the camera's truck in the event.
    pub camera: bool,
    pub when: Option<When>,
    /// The event's drivers it names, by their place in the event (the fear line names the second).
    pub of: Option<&'static [usize]>,
}

const fn p(script: &'static str, text: &'static str) -> Phrase {
    Phrase { script, text, camera: false, when: None, of: None }
}
const fn c(script: &'static str, text: &'static str) -> Phrase {
    Phrase { camera: true, ..p(script, text) }
}
const fn wl(script: &'static str, text: &'static str) -> Phrase {
    Phrase { when: Some(When::PassedLeader), ..p(script, text) }
}
const fn wf(script: &'static str, text: &'static str) -> Phrase {
    Phrase { when: Some(When::NearFinish), ..p(script, text) }
}
const fn of2(script: &'static str, text: &'static str) -> Phrase {
    Phrase { of: Some(&[2]), ..p(script, text) }
}

/// A queued group's figures: `now` groups are said at once (the start, GO); the others have a priority (lower
/// first), the seconds of silence they need (`summit_silence` in a Summit Rumble when given) and the seconds they may
/// wait.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Group {
    pub now: bool,
    pub priority: f64,
    pub silence: f64,
    pub summit_silence: Option<f64>,
    pub life: f64,
}

const NOW: Group = Group { now: true, priority: 0.0, silence: 0.0, summit_silence: None, life: 0.0 };

/// CP3's `commentarySilence` default: every phrase needs 60% of its silence (docs/CP3_EXE_ANALYSIS.md 4.1).
pub const CP3_SILENCE_SCALE: f64 = 0.6;
/// The queue holds at most this many phrases (the game's 32 slots).
pub const QUEUE_SLOTS: usize = 32;
/// The game's FUN_00421600 plays every phrase at 0.7.
pub const COMMENTARY_GAIN: f64 = 0.7;

/// The number clips CP3 says a figure with: 0 to 20, 30, 40 and 50.
pub fn number_clip(n: i64) -> Option<&'static str> {
    const LOW: [&str; 21] = [
        "ZERO.WAV", "ONE.WAV", "TWO.WAV", "THREE.WAV", "FOUR.WAV", "FIVE.WAV", "SIX.WAV", "SEVEN.WAV", "EIGHT.WAV", "NINE.WAV", "TEN.WAV",
        "ELEVEN.WAV", "TWELVE.WAV", "THIRTEEN.WAV", "FOURTEEN.WAV", "FIFTEEN.WAV", "SIXTEEN.WAV", "SEVENTEE.WAV", "EIGHTEEN.WAV", "NINETEEN.WAV",
        "TWENTY.WAV",
    ];
    match n {
        0..=20 => Some(LOW[n as usize]),
        30 => Some("THIRTY.WAV"),
        40 => Some("FORTY.WAV"),
        50 => Some("FIFTY.WAV"),
        _ => None,
    }
}

/// The tables a race's announcer uses (`commentaryTables`).
#[derive(Debug, Clone)]
pub struct CommentaryTables {
    pub phrases: HashMap<&'static str, &'static [Phrase]>,
    pub groups: HashMap<&'static str, Group>,
    pub silence_scale: f64,
    pub cp3: bool,
}

/// Retail's tables, or CP3's with its shorter pauses.
pub fn commentary_tables(cp3: bool) -> CommentaryTables {
    let (phrases, groups, silence_scale) = if cp3 { (C_TABLE, CP3_GROUPS, CP3_SILENCE_SCALE) } else { (R_TABLE, RETAIL_GROUPS, 1.0) };
    CommentaryTables { phrases: phrases.iter().copied().collect(), groups: groups.iter().copied().collect(), silence_scale, cp3 }
}

/// A token of a phrase's script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    Wav(String),
    /// A driver's name clip: `variant` '(' '*' or ')', `arg` from 1.
    Name { variant: char, arg: usize },
    /// CP3's bare `<<n>>`: a number.
    Number { arg: usize },
}

fn angle_arg(t: &str) -> Option<usize> {
    let inner = t.strip_prefix("<<")?.strip_suffix(">>")?;
    if inner.is_empty() || !inner.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    inner.parse().ok()
}

/// The clips in a phrase (`parseSpec`).
pub fn parse_spec(spec: &str) -> Vec<Token> {
    spec.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|t| !t.is_empty())
        .map(|t| {
            let first = t.chars().next().unwrap_or(' ');
            if matches!(first, '(' | ')' | '*') {
                if let Some(arg) = angle_arg(&t[1..]) {
                    return Token::Name { variant: first, arg };
                }
            }
            match angle_arg(t) {
                Some(arg) => Token::Number { arg },
                None => Token::Wav(t.to_string()),
            }
        })
        .collect()
}

/// The clip for a driver name in a voice: `*` the first of the truck's three wave files, `(` the second, `)` the third.
pub fn name_clip(waves: &[String], variant: char) -> Option<&str> {
    let index = match variant {
        '*' => 0,
        '(' => 1,
        _ => 2,
    };
    waves.get(index).map(String::as_str)
}

/// The driver numbers a phrase names (1-based), in order of first use.
pub fn spec_args(spec: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for t in parse_spec(spec) {
        if let Token::Name { arg, .. } = t {
            if !out.contains(&arg) {
                out.push(arg);
            }
        }
    }
    out
}

/// The game's shuffle bag (RANDGEN, 0x421ef0): each draw walks a random number of places along the list, takes the
/// item there and moves it to the back (`createBag`). Draws indices.
#[derive(Debug, Clone)]
pub struct Bag {
    order: Vec<usize>,
}

impl Bag {
    pub fn new(len: usize) -> Bag {
        Bag { order: (0..len).collect() }
    }
    pub fn draw(&mut self, random: &mut dyn FnMut() -> f64) -> usize {
        if self.order.len() < 2 {
            return self.order.first().copied().unwrap_or(0);
        }
        let mut at = 0;
        for _ in 0..100 {
            if (random() * 4.0).floor() == 0.0 {
                break;
            }
            at = if at + 1 >= self.order.len() - 1 { 0 } else { at + 1 };
        }
        let index = self.order.remove(at);
        self.order.push(index);
        index
    }
}

/// A trigger's context (`ctx`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhraseCtx {
    /// The truck the camera follows is in the event (and close, for move and pass).
    pub camera: bool,
    pub passed_leader: bool,
    pub near_finish: bool,
    /// Figures by argument (CP3's drag countdowns: `(2, 20)`).
    pub numbers: Vec<(usize, i64)>,
}

/// A trigger: a group, the drivers it is about (1-based), and its context.
#[derive(Debug, Clone, PartialEq)]
pub struct Trigger {
    pub group: &'static str,
    pub args: Vec<usize>,
    pub ctx: PhraseCtx,
}

/// A phrase drawn to be said: its line, the drivers it names in its own order, and its figures.
#[derive(Debug, Clone, PartialEq)]
pub struct Picked {
    pub script: &'static str,
    pub text: &'static str,
    pub args: Vec<usize>,
    pub numbers: Vec<(usize, i64)>,
}

/// The drivers a phrase names, in its own order: the event's, or those its `of` picks from them (`phraseArgs`).
pub fn phrase_args(phrase: &Phrase, event_args: &[usize]) -> Vec<usize> {
    match phrase.of {
        Some(of) => of.iter().map(|k| event_args.get(k - 1).copied().unwrap_or(0)).collect(),
        None => event_args.to_vec(),
    }
}

/// Each group's shuffle bag (`createPhrasePicker`).
pub struct PhrasePicker {
    phrases: HashMap<&'static str, &'static [Phrase]>,
    bags: HashMap<&'static str, Bag>,
    random: Rand,
}

impl PhrasePicker {
    pub fn new(random: Rand, tables: &CommentaryTables) -> PhrasePicker {
        PhrasePicker { phrases: tables.phrases.clone(), bags: HashMap::new(), random }
    }

    /// The next phrase of a group, or None when the line drawn may not be said (it is used up all the same) or the
    /// group is unknown.
    pub fn pick(&mut self, group: &str, args: &[usize], ctx: &PhraseCtx) -> Option<Picked> {
        let (&key, &list) = self.phrases.get_key_value(group)?;
        let bag = self.bags.entry(key).or_insert_with(|| Bag::new(list.len()));
        let phrase = list.get(bag.draw(&mut *self.random))?;
        if phrase.camera && !ctx.camera {
            return None;
        }
        match phrase.when {
            Some(When::PassedLeader) if !ctx.passed_leader => return None,
            Some(When::NearFinish) if !ctx.near_finish => return None,
            _ => {}
        }
        let args = phrase_args(phrase, args);
        if spec_args(phrase.script).iter().any(|&n| args.get(n - 1).is_none_or(|&a| a < 1)) {
            return None;
        }
        Some(Picked { script: phrase.script, text: phrase.text, args, numbers: ctx.numbers.clone() })
    }
}

/// One queued phrase.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub group: &'static str,
    pub args: Vec<usize>,
    pub ctx: PhraseCtx,
    pub priority: f64,
    pub delay: f64,
    pub life: f64,
    pub silence: f64,
}

/// The game's queue (0x4213a0, `createCommentaryQueue`).
#[derive(Debug, Clone)]
pub struct CommentaryQueue {
    groups: HashMap<&'static str, Group>,
    summit: bool,
    silence_scale: f64,
    slots: Vec<Slot>,
    silence: f64,
}

impl CommentaryQueue {
    pub fn new(summit: bool, tables: &CommentaryTables) -> CommentaryQueue {
        CommentaryQueue { groups: tables.groups.clone(), summit, silence_scale: tables.silence_scale, slots: Vec::new(), silence: 0.0 }
    }

    /// Queue a group's phrase; false for a `now` group, an unknown one, or a full queue.
    pub fn add(&mut self, group: &str, args: Vec<usize>, ctx: PhraseCtx) -> bool {
        let Some((&key, &g)) = self.groups.get_key_value(group) else { return false };
        if g.now || self.slots.len() >= QUEUE_SLOTS {
            return false;
        }
        let silence = if self.summit { g.summit_silence.unwrap_or(g.silence) } else { g.silence };
        self.slots.push(Slot { group: key, args, ctx, priority: g.priority, delay: 0.0, life: g.life, silence: silence * self.silence_scale });
        true
    }

    /// Once a frame: the phrase to say now, or None. The silence counts up only while nothing is said.
    pub fn tick(&mut self, dt: f64, speaking: bool) -> Option<Slot> {
        for s in &mut self.slots {
            s.delay -= dt;
            s.life -= dt;
        }
        self.slots.retain(|s| s.life > 0.0);
        if speaking {
            self.silence = 0.0;
            return None;
        }
        self.silence += dt;
        let silence = self.silence;
        let best = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.delay <= 0.0 && silence >= s.silence)
            .min_by(|(ia, a), (ib, b)| {
                a.priority
                    .partial_cmp(&b.priority)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.delay.partial_cmp(&b.delay).unwrap_or(std::cmp::Ordering::Equal))
                    .then(a.life.partial_cmp(&b.life).unwrap_or(std::cmp::Ordering::Equal))
                    .then(ia.cmp(ib))
            })
            .map(|(i, _)| i)?;
        Some(self.slots.remove(best))
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
    pub fn silence(&self) -> f64 {
        self.silence
    }
}

/// The text of a phrase with the drivers' names put in; `names[n - 1]` is the nth driver's (`phraseText`).
pub fn phrase_text(text: &str, names: &[String]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("<<") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && after[digits.len()..].starts_with(">>") {
            let n: usize = digits.parse().unwrap_or(0);
            if n >= 1 {
                if let Some(name) = names.get(n - 1) {
                    out.push_str(name);
                }
            }
            rest = &after[digits.len() + 2..];
        } else {
            out.push_str("<<");
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// How long a line stays on screen (0x414660): one second and a thirty-second per character.
pub fn text_seconds(text: &str) -> f64 {
    1.0 + text.encode_utf16().count() as f64 / 32.0
}

const R_INTRO_RACE: &[Phrase] = &[
    p("getready.wav", "Get Ready!"),
    p("start_10.wav", "Please fasten your seatbelts and return 'em to the upright position; this is gonna be a little bit bumpy."),
    p("gen_11.wav", "Ready or not, here we go!"),
    p("gen_21.wav", "Are you ready for some down and dirty racing?"),
];
const R_INTRO_SUMMIT: &[Phrase] = &[
    p("gen_19.wav", "Everybody ready to rassle?"),
    p("gen_20.wav", "Let's get ready to rassle."),
    p("start_09.wav", "This is where we separate the men from the boys."),
    p("gen_43.wav", "Now don't go biting anyone's ear off out there."),
    p("sum_14.wav", "Who wants it more?"),
    p("load_05.wav", "Do all roads lead to the top? We'll soon find out."),
];
const R_GO: &[Phrase] = &[
    p("go.wav", ""),
];
const R_FINISH_WINNER: &[Phrase] = &[
    p("whatfin.wav", "What a finish! What a race!"),
    p("(<<1>> crown.wav", "<<1>> takes the monster crown."),
    p("(<<1>> wincirc.wav", "<<1>> is in the winner's circle this time."),
    p("(<<1>> pull.wav *<<2>> allway.wav", "<<1>> pulls it out! It's <<2>> all the way."),
    p("(<<1>> takehome.wav", "<<1>> takes one home."),
    p("(<<1>> cruise.wav", "<<1>> can take a cruise down victory lane."),
    p("win_02.wav )<<1>>", "Looks like today is payday for <<1>>."),
];
const R_HAS_FINISHED: &[Phrase] = &[
    p("(<<1>> hasfin.wav", "<<1>> has finished the race."),
];
const R_HAS_WON: &[Phrase] = &[
    p("(<<1>> haswon.wav", "<<1>> has won the race."),
];
const R_MOVE: &[Phrase] = &[
    p("(<<1>> makemove.wav", "<<1>> is making its move."),
    of2("fear.wav )<<1>>", "This is where the fear starts for <<1>>."),
    c("whobe.wav", "Who's it gonna be?"),
    c("pass_01.wav", "This road ain't big enough for the both of ya."),
];
const R_PASS: &[Phrase] = &[
    c("its.wav *<<1>> allway2.wav", "It's <<1>> all the way."),
    wl("(<<1>> kisslead.wav", "<<1>> can kiss that lead goodbye."),
    c("pass_03b.wav", "Like taking candy from a baby."),
    c("(<<1>> pass_05.wav", "<<1>> shows no mercy."),
    c("(<<1>> pass_06.wav", "<<1>> turns the tables."),
    p("(<<1>> pass_13.wav )<<2>>", "<<1>> inches past <<2>>."),
];
const R_LEAD: &[Phrase] = &[
    p("(<<1>> leadpack.wav", "<<1>> wants to be the leader of the pack."),
    p("(<<1>> makelead.wav", "<<1>> is making its move and going for that lead position."),
    p("betpack.wav *<<1>> holdback.wav", "You can bet the pack is going to try and hold <<1>> back."),
];
const R_EDGE: &[Phrase] = &[
    p("(<<1>> outedge.wav", "<<1>> is taking the outside edge."),
    p("(<<1>> longhome.wav", "<<1>> is taking the long way home."),
];
const R_GOING_YOUR_WAY: &[Phrase] = &[
    p("goway.wav", "When it's going your way, its going your way."),
    p("hardwork.wav )<<1>>", "Hard work pays off for <<1>>."),
    p("pass_03b.wav", "Like taking candy from a baby."),
    p("(<<1>> pass_05.wav", "<<1>> shows no mercy."),
    p("(<<1>> pass_06.wav", "<<1>> turns the tables."),
];
const R_CLASH: &[Phrase] = &[
    c("clash.wav", "Clash of the titans!"),
    p("(<<1>> and1.wav *<<2>> upclose.wav", "<<1>> and <<2>> are getting up close and personal."),
    p("(<<1>> and2.wav *<<2>> headache.wav", "<<1>> and <<2>> are going head to head and somebody's going to end up with a headache."),
    c("pisthead.wav", "That's how pistonheads say hello."),
    c("getatten.wav )<<1>>", "That should get the attention of <<1>>."),
    c("seerear.wav", "How'd you like to see that in your rear view mirror?"),
    c("bitedust.wav", "Another one bites the dust."),
    c("gotbreak.wav", "That's gotta break the heart of any competitor."),
    c("crash_01.wav", "Nothing a little plastic surgery can't fix."),
    c("crash_05.wav", "Bam! Who's passing out the harps and the halos?"),
    c("crash_08.wav", "Hey, that's coming out of somebody's paycheck."),
    c("crash_11.wav", "Oh, the humanity."),
    c("add_01.wav", "That's gonna leave a mark!"),
];
const R_COW: &[Phrase] = &[
    p("gen_14.wav", "Cowabunga!"),
];
const R_WATER: &[Phrase] = &[
    p("(<<1>> walkwatr.wav", "<<1>> is walking on water."),
    p("(<<1>> overhead.wav", "<<1>> may be in over its head."),
    p("(<<1>> fishing.wav", "<<1>> has gone fishing."),
    c("amphib.wav", "I've heard of amphibious cars, but this is ridiculous."),
    p("(<<1>> drink.wav", "<<1>> has gone in the drink."),
    p("(<<1>> terr_02.wav", "<<1>> is doing it in the drink."),
    p("(<<1>> water_01.wav", "<<1>> wants to sail the seven seas."),
];
const R_SPIN: &[Phrase] = &[
    p("olympic.wav", "This could be an Olympic event in the year 2000."),
    p("tripaxle.wav", "What's next, a triple axel from the double axle?"),
];
const R_ICE: &[Phrase] = &[
    p("chains.wav", "Chains will not, I repeat, will not be required for this event."),
    p("idonthnk.wav *<<1>> chains2.wav", "I don't think <<1>> will need chains for this event."),
];
const R_AIR: &[Phrase] = &[
    p("(<<1>> doingair.wav", "<<1>> is doing it in the air."),
    wf("(<<1>> flyfin.wav", "<<1>> is flying to the finish line."),
    p("(<<1>> terr_03.wav", "<<1>>'s got four big wheels but ain't using any of 'em!"),
    p("terr_04a.wav *<<1>>, terr_04b.wav", "Here comes <<1>>, duck and cover!"),
    p("(<<1>> terr_05.wav", "<<1>> is reaching for the stars."),
];
const R_ROLL: &[Phrase] = &[
    p("rollbaby.wav", "Roll baby roll."),
    p("beethov.wav", "Roll over Beethoven."),
    p("(<<1>> crshdest.wav", "<<1>> has crashed, leaving an incredible path of destruction behind it."),
];
const R_WHEELIE: &[Phrase] = &[
    p("(<<1>> hangten.wav", "<<1>> is hanging ten."),
    p("(<<1>> tippytoe.wav", "<<1>> is on its tippy toes."),
    p("leaninto.wav", "Lean into it."),
];
const R_FLIPPED: &[Phrase] = &[
    p("(<<1>> bellyup.wav", "<<1>> has gone belly side up, so the whirly bird's gonna fix 'em up."),
    c("ridediff.wav", "Now for a ride of a different sort."),
    p("ourbuddy.wav *<<1>> needhand.wav", "Our old buddy <<1>> needs a helping hand."),
    c("whirly.wav", "The whirly bird's comin' in."),
    c("whirly2.wav", "They're calling in the whirly bird for the big flip."),
    p("(<<1>> hook.wav", "<<1>> is on the hook."),
];
const R_MISSED_CHECKPOINT: &[Phrase] = &[
    p("gen_35.wav", "Now listen.  What part of the word \"checkpoint\" do you not understand?"),
    p("(<<1>> checkpnt.wav", "<<1>> has just missed a checkpoint. Turn around buddy."),
];
const R_STEALTH: &[Phrase] = &[
    p("(<<1>> add_15.wav", "<<1>> is driving in the stealth mode."),
    c("add_17.wav", "Watch those tail lights."),
];
const R_BLIMP: &[Phrase] = &[
    p("blimp_01.wav", ""),
    p("blimp_02.wav", ""),
];
const R_TABLE: &[(&str, &[Phrase])] = &[
    ("introRace", R_INTRO_RACE),
    ("introSummit", R_INTRO_SUMMIT),
    ("go", R_GO),
    ("finishWinner", R_FINISH_WINNER),
    ("hasFinished", R_HAS_FINISHED),
    ("hasWon", R_HAS_WON),
    ("move", R_MOVE),
    ("pass", R_PASS),
    ("lead", R_LEAD),
    ("edge", R_EDGE),
    ("goingYourWay", R_GOING_YOUR_WAY),
    ("clash", R_CLASH),
    ("cow", R_COW),
    ("water", R_WATER),
    ("spin", R_SPIN),
    ("ice", R_ICE),
    ("air", R_AIR),
    ("roll", R_ROLL),
    ("wheelie", R_WHEELIE),
    ("flipped", R_FLIPPED),
    ("missedCheckpoint", R_MISSED_CHECKPOINT),
    ("stealth", R_STEALTH),
    ("blimp", R_BLIMP),
];

const C_INTRO_RACE: &[Phrase] = &[
    p("getready.wav", "Get Ready!"),
    p("start_10.wav", "Please fasten your seatbelts and return 'em to the upright position; this is gonna be a little bit bumpy."),
    p("gen_11.wav", "Ready or not, here we go!"),
    p("gen_21.wav", "Are you ready for some down and dirty racing?"),
    p("start_01.wav", "Those trucks are lighting the fires and smoking the tires."),
    p("start_02.wav", "Those trucks are lighting the fires and smoking the tires. Let's go."),
    p("start_07.wav", "Here comes the big boys."),
    p("start_11.wav", "Just because you have a truck, doesn't mean you can drive. Let's see what you got."),
    p("start_12.wav", "Hey buddy, ready to get muddy?"),
    p("start_18.wav", "Ah, how do I love these trucks. Let me count the ways."),
    p("stump_01.wav", "Now is the time to make some tracks."),
    p("rock_04.wav", "Who's it gonna be at the back of this pack?"),
    p("whobe2.wav", "Who's it gonna be?"),
    p("coltry.wav", "They're gonna give it the old college try, although frankly, I don't think these drivers went to college."),
    p("tearstan.wav", "They'll be tearing down the grandstands when they see this."),
    p("prove.wav", "These trucks are out to prove something."),
    p("tuffrace.wav", "This is one tough race."),
];
const C_INTRO_SUMMIT: &[Phrase] = &[
    p("gen_19.wav", "Everybody ready to rassle?"),
    p("gen_20.wav", "Let's get ready to rassle."),
    p("start_09.wav", "This is where we separate the men from the boys."),
    p("gen_43.wav", "Now don't go biting anyone's ear off out there."),
    p("sum_14.wav", "Who wants it more?"),
    p("load_05.wav", "Do all roads lead to the top? We'll soon find out."),
    p("king_01.wav", "Train tracks, trucks and trestles, it doesn't get much better than this."),
    p("load_07.wav", "Let's get inside the squared circle."),
    p("sum_12.wav", "Prepare yourself, this ain't no funhouse."),
    p("sum_13.wav", "This is the part of town that yo' mamma always warned you about."),
    p("add_12.wav", "There can only be one."),
    p("whobe2.wav", "Who's it gonna be?"),
    p("coltry.wav", "They're gonna give it the old college try, although frankly, I don't think these drivers went to college."),
];
const C_GO: &[Phrase] = &[
    p("go.wav", ""),
];
const C_FINISH_WINNER: &[Phrase] = &[
    p("(<<1>> haswon.wav", "<<1>> has won the race."),
    p("(<<1>> stage12.wav", "<<1>> has won the race."),
    p("(<<1>> hasone.wav", "<<1>> has won the race."),
    p("whatfin.wav", "What a finish! What a race!"),
    p("(<<1>> crown.wav", "<<1>> takes the monster crown."),
    p("(<<1>> wincirc.wav", "<<1>> is in the winner's circle this time."),
    p("(<<1>> pull.wav *<<2>> allway.wav", "<<1>> pulls it out! It's <<2>> all the way."),
    p("(<<1>> takehome.wav", "<<1>> takes one home."),
    p("(<<1>> cruise.wav", "<<1>> can take a cruise down victory lane."),
    p("win_02.wav )<<1>>", "Looks like today is payday for <<1>>."),
    p("win_01.wav", "There's no day like payday."),
];
const C_HAS_FINISHED: &[Phrase] = &[
    p("(<<1>> hasfin.wav", "<<1>> has finished the race."),
];
const C_HAS_WON: &[Phrase] = &[
    p("(<<1>> haswon.wav", "<<1>> has won the race."),
];
const C_MOVE: &[Phrase] = &[
    p("(<<1>> makemove.wav", "<<1>> is making its move."),
    of2("fear.wav )<<1>>", "This is where the fear starts for <<1>>."),
    c("whobe.wav", "Who's it gonna be?"),
    c("pass_01.wav", "This road ain't big enough for the both of ya."),
    c("pass_10.wav )<<1>>", "Abandon all hope, here comes <<1>>."),
    c("pass_12a.wav *<<1>> pass_12b.wav", "My oh my, <<1>> is making the move."),
    c("pass_08.wav", "Hell has no fury like a Monster Truck scorned."),
    c("(<<1>> start_08.wav", "<<1>> is a truck with a mission."),
];
const C_PASS: &[Phrase] = &[
    c("its.wav *<<1>> allway2.wav", "It's <<1>> all the way."),
    wl("(<<1>> kisslead.wav", "<<1>> can kiss that lead goodbye."),
    c("pass_03b.wav", "Like taking candy from a baby."),
    c("(<<1>> pass_05.wav", "<<1>> shows no mercy."),
    c("(<<1>> pass_06.wav", "<<1>> turns the tables."),
    p("(<<1>> pass_13.wav )<<2>>", "<<1>> inches past <<2>>."),
    c("(<<1>> pass_09.wav", "<<1>> has turned the tables."),
    c("pass_14.wav", "The worm has turned."),
    c("track_4a.wav *<<1>> track_4b.wav", "Looks like <<1>> made a deal with the local witchdoctor."),
    c("pass_11.wav", "Drive, you magnificent Monster Truck. Drive."),
];
const C_LEAD: &[Phrase] = &[
    p("(<<1>> leadpack.wav", "<<1>> wants to be the leader of the pack."),
    p("(<<1>> makelead.wav", "<<1>> is making its move and going for that lead position."),
    p("betpack.wav *<<1>> holdback.wav", "You can bet the pack is going to try and hold <<1>> back."),
];
const C_EDGE: &[Phrase] = &[
    p("(<<1>> outedge.wav", "<<1>> is taking the outside edge."),
    p("(<<1>> longhome.wav", "<<1>> is taking the long way home."),
];
const C_GOING_YOUR_WAY: &[Phrase] = &[
    p("goway.wav", "When it's going your way, its going your way."),
    p("hardwork.wav )<<1>>", "Hard work pays off for <<1>>."),
    p("pass_03b.wav", "Like taking candy from a baby."),
    p("(<<1>> pass_05.wav", "<<1>> shows no mercy."),
    p("(<<1>> pass_06.wav", "<<1>> turns the tables."),
];
const C_CLASH: &[Phrase] = &[
    c("clash.wav", "Clash of the titans!"),
    p("(<<1>> and1.wav *<<2>> upclose.wav", "<<1>> and <<2>> are getting up close and personal."),
    p("(<<1>> and2.wav *<<2>> headache.wav", "<<1>> and <<2>> are going head to head and somebody's going to end up with a headache."),
    c("pisthead.wav", "That's how pistonheads say hello."),
    c("getatten.wav )<<1>>", "That should get the attention of <<1>>."),
    c("seerear.wav", "How'd you like to see that in your rear view mirror?"),
    c("bitedust.wav", "Another one bites the dust."),
    c("gotbreak.wav", "That's gotta break the heart of any competitor."),
    c("crash_01.wav", "Nothing a little plastic surgery can't fix."),
    c("crash_05.wav", "Bam! Who's passing out the harps and the halos?"),
    c("crash_08.wav", "Hey, that's coming out of somebody's paycheck."),
    c("crash_11.wav", "Oh, the humanity."),
    c("add_01.wav", "That's gonna leave a mark!"),
    c("crash_09.wav", "This one is off the Richter scale."),
    c("crash_12.wav", "Knocks one out of the park."),
    c("crash_13.wav", "Maybe down for the count."),
    c("crash_14.wav", "Just opened a big ol' can of whoop ass on those other trucks."),
    c("crash_15.wav", "Just opened a big ol' can of whoop ass on the competition."),
    c("crash_16.wav", "Demolition Derby time!"),
    c("add_24.wav", "That boy ain't right."),
    c("gen_07.wav", "What the heck was that?"),
    c("(<<1>> game_01.wav", "<<1>> will not budge."),
    c("(<<1>> sum_18.wav", "<<1>> takes a direct hit."),
    c("add_31.wav", "Those wrestle trucks are hard to beat."),
    c("gen_29.wav", "Sic 'em."),
    c("sum_19.wav", "Clash of the titans."),
    c("mkeblood.wav", "That'll make your blood start flowin'."),
    p("(<<2>> gen_23.wav", "<<2>> is having the other truck for lunch."),
];
const C_COW: &[Phrase] = &[
    p("gen_14.wav", "Cowabunga!"),
];
const C_WATER: &[Phrase] = &[
    p("(<<1>> walkwatr.wav", "<<1>> is walking on water."),
    p("(<<1>> overhead.wav", "<<1>> may be in over its head."),
    p("(<<1>> fishing.wav", "<<1>> has gone fishing."),
    c("amphib.wav", "I've heard of amphibious cars, but this is ridiculous."),
    p("(<<1>> drink.wav", "<<1>> has gone in the drink."),
    p("(<<1>> terr_02.wav", "<<1>> is doing it in the drink."),
    p("(<<1>> water_01.wav", "<<1>> wants to sail the seven seas."),
];
const C_SPIN: &[Phrase] = &[
    p("olympic.wav", "This could be an Olympic event in the year 2000."),
    p("tripaxle.wav", "What's next, a triple axel from the double axle?"),
    p("rink_01.wav", "What about the pairs competition?"),
];
const C_ICE: &[Phrase] = &[
    p("chains.wav", "Chains will not, I repeat, will not be required for this event."),
    p("idonthnk.wav *<<1>> chains2.wav", "I don't think <<1>> will need chains for this event."),
];
const C_AIR: &[Phrase] = &[
    p("(<<1>> doingair.wav", "<<1>> is doing it in the air."),
    wf("(<<1>> flyfin.wav", "<<1>> is flying to the finish line."),
    p("(<<1>> terr_03.wav", "<<1>>'s got four big wheels but ain't using any of 'em!"),
    p("terr_04a.wav *<<1>>, terr_04b.wav", "Here comes <<1>>, duck and cover!"),
    p("(<<1>> terr_05.wav", "<<1>> is reaching for the stars."),
];
const C_ROLL: &[Phrase] = &[
    p("rollbaby.wav", "Roll baby roll."),
    p("beethov.wav", "Roll over Beethoven."),
    p("(<<1>> crshdest.wav", "<<1>> has crashed, leaving an incredible path of destruction behind it."),
];
const C_WHEELIE: &[Phrase] = &[
    p("(<<1>> hangten.wav", "<<1>> is hanging ten."),
    p("(<<1>> tippytoe.wav", "<<1>> is on its tippy toes."),
    p("leaninto.wav", "Lean into it."),
];
const C_FLIPPED: &[Phrase] = &[
    p("(<<1>> bellyup.wav", "<<1>> has gone belly side up, so the whirly bird's gonna fix 'em up."),
    c("ridediff.wav", "Now for a ride of a different sort."),
    p("ourbuddy.wav *<<1>> needhand.wav", "Our old buddy <<1>> needs a helping hand."),
    c("whirly.wav", "The whirly bird's comin' in."),
    c("whirly2.wav", "They're calling in the whirly bird for the big flip."),
    p("(<<1>> hook.wav", "<<1>> is on the hook."),
    c("gen_09.wav", "Looks like that truck had one too many."),
    c("gen_15.wav", "The big trucks cometh."),
    p("gen_16a.wav *<<1>> gen_16b.wav", "The <<1>> cometh."),
    c("gen_30.wav", "Spoken like a true champion."),
    c("gen_32.wav", "I have never seen anything like that before."),
    c("gen_40.wav", "Un-freaking-believable."),
    c("smelrose.wav", "I've heard of stopping to smell the roses, but this is ridiculous."),
    p("(<<1>> overcent.wav", "<<1>> has gone over to say hello to the neighbors, which means the truck's out of the competition."),
    c("thunkit.wav", "Who would've thunk it?"),
    c("gen_04.wav", "When going your way, it's still going your way."),
    c("unbeliev.wav", "Unbelievable!"),
    c("keepontr.wav", "Keep on truckin'."),
];
const C_MISSED_CHECKPOINT: &[Phrase] = &[
    p("gen_03.wav", "Don't forget to hit your checkpoints."),
    p("gen_35.wav", "Now listen.  What part of the word \"checkpoint\" do you not understand?"),
    p("(<<1>> checkpnt.wav", "<<1>> has just missed a checkpoint. Turn around buddy."),
];
const C_STEALTH: &[Phrase] = &[
    p("(<<1>> add_15.wav", "<<1>> is driving in the stealth mode."),
    c("add_17.wav", "Watch those tail lights."),
];
const C_BLIMP: &[Phrase] = &[
    p("blimp_01.wav", ""),
    p("blimp_02.wav", ""),
    p("blimp_03.wav", "And now for the blimp side view."),
];
const C_INTRO_SNAKE: &[Phrase] = &[
    p("snake_01.wav", "In Snake Canyon country, the secret to success is to slither past all those other suckers."),
    p("snake_02.wav", "Which one of you reptiles is going to be king of Snake Canyon?"),
];
const C_INTRO_NIGHT: &[Phrase] = &[
    p("night_01.wav", "Hey, who turned out all the lights?"),
    p("night_02.wav", "These trucks are doing it on the dark side."),
];
const C_INTRO_SNOW: &[Phrase] = &[
    p("snow_01.wav", "Looks like Frosty is in for one wild ride!"),
    p("snow_02.wav", "Trucketh in a winter wonderland."),
];
const C_INTRO_FOG: &[Phrase] = &[
    p("fog_01.wav", "I cannot see a thing."),
    p("fog_02.wav", ""),
    p("fog_03.wav", "What's up ahead? Danged if I know."),
    p("fog_04.wav", "This stuff is thicker than molasses in January."),
    p("fog_05.wav", "It's as clear as mud out there."),
    p("wea_02.wav", "Looks like we all got blindfolds on. I can't see a thing!"),
];
const C_FINAL_LAP: &[Phrase] = &[
    p("add_35.wav", "One more lap to go."),
];
const C_SIGN: &[Phrase] = &[
    p("(<<1>> signcake.wav", "<<1>> specialty: road sign pancakes."),
    p("truktime.wav", "Signs of monster truckin' times."),
    p("alivkill.wav", "If that were alive, it'd be roadkill now."),
];
const C_BARRICADE: &[Phrase] = &[
    p("(<<1>> detour.wav", "<<1>> is looking for a detour."),
];
const C_TRAIN: &[Phrase] = &[
    p("train_01.wav", "That ain't no love train comin' down the tracks. Watch out!"),
    p("train_02.wav", "The score as it stands right now... Big Giant Train: 1, Monster Truck: 0"),
    p("train_03.wav", "If you wanna ride that train, you gotta buy a ticket."),
];
const C_SUMMIT_HOLD: &[Phrase] = &[
    p("(<<1>> sum_05.wav", "<<1>> appears to be glued to the top of that thing."),
    p("(<<1>> sum_07.wav", "<<1>> is standing its ground."),
    p("(<<1>> sum_08.wav", "<<1>> won't budge. How long can he stay up there?"),
    p("add_33.wav", "The points continue to pour on."),
    p("add_34.wav )<<1>>", "The points are piling up for <<1>>."),
    p("game_02.wav", "And the clock continues to tick away."),
];
const C_SUMMIT_KNOCKED: &[Phrase] = &[
    p("(<<1>> add_02.wav", "<<1>> has left the building."),
    p("(<<1>> add_05.wav", "<<1>> has taken a leave of absence."),
    p("(<<1>> add_06.wav", "<<1>> has fallen off the summit."),
    p("sum_17.wav", "Look out below!"),
    p("terr_12.wav", "Maybe down for the count. No, he's on his feet again!"),
];
const C_SUMMIT_OUT: &[Phrase] = &[
    p("(<<1>> add_10.wav", "<<1>> steps out of the ring."),
];
const C_SUMMIT_LEADER: &[Phrase] = &[
    p("(<<1>> add_03.wav", "<<1>> has taken over the summit."),
    p("add_04a.wav *<<1>> add_04b.wav", "Now <<1>> is on top."),
    p("(<<1>> add_11.wav", "<<1>> takes the top."),
    p("(<<1>> game_06.wav", "<<1>> is dominating the summit."),
    p("(<<1>> gen_28.wav", "<<1>> turns the tables."),
    p("(<<1>> gen_37.wav", "<<1>> is kicking up mud and taking names."),
    p("gen_41.wav", "Un-freaking-stoppable."),
    p("game_07.wav", "Who says it's lonely at the top?"),
    p("add_21.wav", "Yeehaw!"),
];
const C_DRAG_PRESTAGE_TIME: &[Phrase] = &[
    p("(<<1>> STAGE5.WAV <<2>> SECONDS.WAV STAGE6.WAV", "<<1>> has <<2>> seconds to prestage."),
];
const C_DRAG_STAGE_TIME: &[Phrase] = &[
    p("(<<1>> STAGE5.WAV <<2>> SECONDS.WAV STAGE7.WAV", "<<1>> has <<2>> seconds to stage."),
];
const C_DRAG_PRESTAGED: &[Phrase] = &[
    p("(<<1>> STAGE1.WAV", "<<1>> is prestaged."),
];
const C_DRAG_STAGED: &[Phrase] = &[
    p("(<<1>> STAGE2.WAV", "<<1>> is staged."),
];
const C_DRAG_RED_LIGHT: &[Phrase] = &[
    p("(<<1>> STAGE3.WAV", "<<1>> has red lighted."),
];
const C_DRAG_JUMP: &[Phrase] = &[
    p("(<<1>> stage4.wav )<<2>>", "<<1>> has the jump on <<2>>."),
];
const C_DRAG_CENTRE_LINE: &[Phrase] = &[
    p("(<<1>> STAGE8.WAV", "<<1>> has been disqualified for crossing the center line."),
];
const C_DRAG_OUTSIDE_EDGE: &[Phrase] = &[
    p("(<<1>> STAGE13.WAV", "<<1>> has been disqualified for crossing the outside edge."),
];
const C_DRAG_REVERSING: &[Phrase] = &[
    p("(<<1>> STAGE14.WAV", "<<1>> has been disqualified for reversing on the track."),
];
const C_DRAG_TIME_LIMIT: &[Phrase] = &[
    p("(<<1>> STAGE9.WAV", "<<1>> has been disqualified for exceeding the time limit."),
];
const C_DRAG_HEAT_WINNER: &[Phrase] = &[
    p("(<<1>> STAGE11.WAV", "<<1>> has won the heat."),
];
const C_TABLE: &[(&str, &[Phrase])] = &[
    ("introRace", C_INTRO_RACE),
    ("introSummit", C_INTRO_SUMMIT),
    ("go", C_GO),
    ("finishWinner", C_FINISH_WINNER),
    ("hasFinished", C_HAS_FINISHED),
    ("hasWon", C_HAS_WON),
    ("move", C_MOVE),
    ("pass", C_PASS),
    ("lead", C_LEAD),
    ("edge", C_EDGE),
    ("goingYourWay", C_GOING_YOUR_WAY),
    ("clash", C_CLASH),
    ("cow", C_COW),
    ("water", C_WATER),
    ("spin", C_SPIN),
    ("ice", C_ICE),
    ("air", C_AIR),
    ("roll", C_ROLL),
    ("wheelie", C_WHEELIE),
    ("flipped", C_FLIPPED),
    ("missedCheckpoint", C_MISSED_CHECKPOINT),
    ("stealth", C_STEALTH),
    ("blimp", C_BLIMP),
    ("introSnake", C_INTRO_SNAKE),
    ("introNight", C_INTRO_NIGHT),
    ("introSnow", C_INTRO_SNOW),
    ("introFog", C_INTRO_FOG),
    ("finalLap", C_FINAL_LAP),
    ("sign", C_SIGN),
    ("barricade", C_BARRICADE),
    ("train", C_TRAIN),
    ("summitHold", C_SUMMIT_HOLD),
    ("summitKnocked", C_SUMMIT_KNOCKED),
    ("summitOut", C_SUMMIT_OUT),
    ("summitLeader", C_SUMMIT_LEADER),
    ("dragPrestageTime", C_DRAG_PRESTAGE_TIME),
    ("dragStageTime", C_DRAG_STAGE_TIME),
    ("dragPrestaged", C_DRAG_PRESTAGED),
    ("dragStaged", C_DRAG_STAGED),
    ("dragRedLight", C_DRAG_RED_LIGHT),
    ("dragJump", C_DRAG_JUMP),
    ("dragCentreLine", C_DRAG_CENTRE_LINE),
    ("dragOutsideEdge", C_DRAG_OUTSIDE_EDGE),
    ("dragReversing", C_DRAG_REVERSING),
    ("dragTimeLimit", C_DRAG_TIME_LIMIT),
    ("dragHeatWinner", C_DRAG_HEAT_WINNER),
];

pub const RETAIL_GROUPS: &[(&str, Group)] = &[
    ("introRace", NOW),
    ("introSummit", NOW),
    ("go", NOW),
    ("finishWinner", Group { now: false, priority: 0.0, silence: 0.0, summit_silence: None, life: 1.0 }),
    ("hasWon", Group { now: false, priority: 0.0, silence: 0.0, summit_silence: None, life: 1.0 }),
    ("hasFinished", Group { now: false, priority: 5.0, silence: 2.0, summit_silence: None, life: 3.0 }),
    ("move", Group { now: false, priority: 10.0, silence: 6.0, summit_silence: None, life: 3.0 }),
    ("pass", Group { now: false, priority: 8.0, silence: 6.0, summit_silence: None, life: 2.5 }),
    ("lead", Group { now: false, priority: 6.0, silence: 6.0, summit_silence: None, life: 2.5 }),
    ("edge", Group { now: false, priority: 15.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("goingYourWay", Group { now: false, priority: 8.0, silence: 6.0, summit_silence: None, life: 2.5 }),
    ("clash", Group { now: false, priority: 4.0, silence: 3.0, summit_silence: Some(8.0), life: 2.0 }),
    ("cow", Group { now: false, priority: 10.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("water", Group { now: false, priority: 15.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("spin", Group { now: false, priority: 15.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("ice", Group { now: false, priority: 15.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("air", Group { now: false, priority: 13.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("roll", Group { now: false, priority: 13.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("wheelie", Group { now: false, priority: 20.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("flipped", Group { now: false, priority: 2.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("missedCheckpoint", Group { now: false, priority: 2.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("stealth", Group { now: false, priority: 10.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("blimp", Group { now: false, priority: 100.0, silence: 5.0, summit_silence: None, life: 0.1 }),
];

pub const CP3_GROUPS: &[(&str, Group)] = &[
    ("introRace", NOW),
    ("introSummit", NOW),
    ("go", NOW),
    ("finishWinner", Group { now: false, priority: 0.0, silence: 0.0, summit_silence: None, life: 8.0 }),
    ("hasWon", Group { now: false, priority: 0.0, silence: 0.0, summit_silence: None, life: 8.0 }),
    ("hasFinished", Group { now: false, priority: 5.0, silence: 2.0, summit_silence: None, life: 3.0 }),
    ("move", Group { now: false, priority: 10.0, silence: 6.0, summit_silence: None, life: 3.0 }),
    ("pass", Group { now: false, priority: 8.0, silence: 6.0, summit_silence: None, life: 2.5 }),
    ("lead", Group { now: false, priority: 6.0, silence: 6.0, summit_silence: None, life: 2.5 }),
    ("edge", Group { now: false, priority: 15.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("goingYourWay", Group { now: false, priority: 8.0, silence: 6.0, summit_silence: None, life: 2.5 }),
    ("clash", Group { now: false, priority: 4.0, silence: 3.0, summit_silence: Some(8.0), life: 2.0 }),
    ("cow", Group { now: false, priority: 10.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("water", Group { now: false, priority: 15.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("spin", Group { now: false, priority: 15.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("ice", Group { now: false, priority: 15.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("air", Group { now: false, priority: 13.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("roll", Group { now: false, priority: 13.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("wheelie", Group { now: false, priority: 20.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("flipped", Group { now: false, priority: 2.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("missedCheckpoint", Group { now: false, priority: 2.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("stealth", Group { now: false, priority: 10.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("blimp", Group { now: false, priority: 100.0, silence: 5.0, summit_silence: None, life: 0.1 }),
    ("introSnake", NOW),
    ("introNight", NOW),
    ("introSnow", NOW),
    ("introFog", NOW),
    ("finalLap", Group { now: false, priority: 3.0, silence: 0.5, summit_silence: None, life: 8.0 }),
    ("sign", Group { now: false, priority: 10.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("barricade", Group { now: false, priority: 10.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("train", Group { now: false, priority: 10.0, silence: 8.0, summit_silence: None, life: 3.0 }),
    ("summitHold", Group { now: false, priority: 16.0, silence: 14.0, summit_silence: None, life: 3.0 }),
    ("summitKnocked", Group { now: false, priority: 6.0, silence: 4.0, summit_silence: None, life: 1.5 }),
    ("summitOut", Group { now: false, priority: 12.0, silence: 8.0, summit_silence: None, life: 1.5 }),
    ("summitLeader", Group { now: false, priority: 8.0, silence: 5.0, summit_silence: None, life: 2.0 }),
    ("dragPrestageTime", NOW),
    ("dragStageTime", NOW),
    ("dragPrestaged", NOW),
    ("dragStaged", NOW),
    ("dragRedLight", Group { now: false, priority: 1.0, silence: 0.0, summit_silence: None, life: 8.0 }),
    ("dragJump", Group { now: false, priority: 6.0, silence: 0.0, summit_silence: None, life: 3.0 }),
    ("dragCentreLine", Group { now: false, priority: 1.0, silence: 0.0, summit_silence: None, life: 8.0 }),
    ("dragOutsideEdge", Group { now: false, priority: 1.0, silence: 0.0, summit_silence: None, life: 8.0 }),
    ("dragReversing", Group { now: false, priority: 1.0, silence: 0.0, summit_silence: None, life: 8.0 }),
    ("dragTimeLimit", Group { now: false, priority: 1.0, silence: 0.0, summit_silence: None, life: 8.0 }),
    ("dragHeatWinner", Group { now: false, priority: 0.0, silence: 0.0, summit_silence: None, life: 8.0 }),
];


#[cfg(test)]
mod tests {
    use super::*;

    fn rand(v: f64) -> Rand {
        Box::new(move || v)
    }

    #[test]
    fn a_phrase_script() {
        assert_eq!(
            parse_spec("(<<1>> pull.wav *<<2>> allway.wav"),
            vec![
                Token::Name { variant: '(', arg: 1 },
                Token::Wav("pull.wav".into()),
                Token::Name { variant: '*', arg: 2 },
                Token::Wav("allway.wav".into())
            ]
        );
        let kinds: Vec<bool> = parse_spec("terr_04a.wav *<<1>>, terr_04b.wav").iter().map(|t| matches!(t, Token::Wav(_))).collect();
        assert_eq!(kinds, [true, false, true]);
        assert_eq!(spec_args("(<<1>> pass_13.wav )<<2>>"), [1, 2]);
        let waves: Vec<String> = ["bfootf.wav", "bfootu.wav", "bfootd.wav"].map(String::from).to_vec();
        assert_eq!(name_clip(&waves, '*'), Some("bfootf.wav"));
        assert_eq!(name_clip(&waves, '('), Some("bfootu.wav"));
        assert_eq!(name_clip(&waves, ')'), Some("bfootd.wav"));
    }

    #[test]
    fn every_phrase_parses_and_names_its_drivers() {
        for cp3 in [false, true] {
            let t = commentary_tables(cp3);
            for (group, list) in &t.phrases {
                assert!(t.groups.contains_key(group), "{group} has figures");
                for p in list.iter() {
                    assert!(parse_spec(p.script).iter().any(|t| matches!(t, Token::Wav(_))), "{group}: {}", p.script);
                    if *group != "go" && *group != "blimp" && p.script != "fog_02.wav" {
                        assert!(!p.text.is_empty(), "{group}: {} has a line", p.script);
                    }
                    let args = spec_args(p.script);
                    let nums: Vec<usize> = parse_spec(p.script).iter().filter_map(|t| if let Token::Number { arg } = t { Some(*arg) } else { None }).collect();
                    for n in 1..=3 {
                        if p.text.contains(&format!("<<{n}>>")) {
                            assert!(args.contains(&n) || nums.contains(&n), "{group}: {}", p.text);
                        }
                    }
                }
            }
        }
        let g = commentary_tables(false).groups;
        assert_eq!((g["move"].priority, g["move"].silence, g["move"].life), (10.0, 6.0, 3.0));
        assert_eq!((g["clash"].priority, g["clash"].silence, g["clash"].summit_silence, g["clash"].life), (4.0, 3.0, Some(8.0), 2.0));
    }

    #[test]
    fn the_bag_never_draws_the_last_again() {
        let mut seed: u64 = 7;
        let mut random = move || {
            seed = (seed * 16807) % 2147483647;
            seed as f64 / 2147483647.0
        };
        let mut bag = Bag::new(4);
        let mut last = None;
        for _ in 0..200 {
            let item = bag.draw(&mut random);
            assert_ne!(Some(item), last);
            last = Some(item);
        }
        assert_eq!(Bag::new(1).draw(&mut || 0.5), 0);
    }

    #[test]
    fn the_queue() {
        let t = commentary_tables(false);
        let mut q = CommentaryQueue::new(false, &t);
        q.add("move", vec![1, 2], PhraseCtx::default());
        q.add("clash", vec![1, 3], PhraseCtx::default());
        q.add("missedCheckpoint", vec![1], PhraseCtx::default());
        assert_eq!(q.tick(0.1, true), None);
        assert_eq!(q.tick(2.0, false), None);
        let mut got = None;
        let mut s = 0.0;
        while s < 2.0 && got.is_none() {
            got = q.tick(0.1, false);
            s += 0.1;
        }
        assert_eq!(got, None);
        let mut r = CommentaryQueue::new(false, &t);
        r.add("hasFinished", vec![1], PhraseCtx::default());
        r.add("finishWinner", vec![2], PhraseCtx::default());
        assert_eq!(r.tick(0.05, false).unwrap().group, "finishWinner");
        assert_eq!(r.tick(0.05, false), None);
        let mut next = None;
        let mut s = 0.0;
        while s < 2.5 && next.is_none() {
            next = r.tick(0.05, false);
            s += 0.05;
        }
        assert_eq!(next.unwrap().group, "hasFinished");
        let mut full = CommentaryQueue::new(false, &t);
        for _ in 0..QUEUE_SLOTS + 5 {
            full.add("air", vec![1], PhraseCtx::default());
        }
        assert_eq!(full.len(), QUEUE_SLOTS);
        assert!(CommentaryQueue::new(true, &t).add("clash", vec![1, 2], PhraseCtx::default()));
        assert!(!full.add("go", vec![], PhraseCtx::default()));
    }

    #[test]
    fn camera_lines_and_the_fear_line() {
        let t = commentary_tables(false);
        let mut p = PhrasePicker::new(rand(0.0), &t);
        let none = PhraseCtx::default();
        assert_eq!(p.pick("move", &[1, 4], &none).unwrap().script, "(<<1>> makemove.wav");
        let fear = p.pick("move", &[1, 4], &none).unwrap();
        assert_eq!(fear.script, "fear.wav )<<1>>");
        assert_eq!(fear.args, [4]);
        assert_eq!(p.pick("move", &[1, 4], &none), None);
        assert_eq!(PhrasePicker::new(rand(0.0), &t).pick("air", &[1], &none).unwrap().script, "(<<1>> doingair.wav");
        assert_eq!(phrase_text("<<1>> inches past <<2>>.", &["Mark".into(), "Greg".into()]), "Mark inches past Greg.");
        assert!((text_seconds(&"x".repeat(32)) - 2.0).abs() < 1e-9);
        assert_eq!(p.pick("nonsense", &[], &none), None);
    }

    #[test]
    fn cp3_tables() {
        let retail = commentary_tables(false);
        let cp3 = commentary_tables(true);
        assert_eq!(retail.silence_scale, 1.0);
        assert_eq!(cp3.silence_scale, 0.6);
        for (group, lines) in &retail.phrases {
            for p in lines.iter() {
                assert!(cp3.phrases[group].iter().any(|q| q.script == p.script), "{group} keeps {}", p.script);
            }
        }
        let sizes = [("introRace", 17), ("introSummit", 13), ("move", 8), ("pass", 10), ("clash", 28), ("flipped", 18), ("finishWinner", 11), ("missedCheckpoint", 3), ("spin", 3), ("blimp", 3)];
        for (g, n) in sizes {
            assert_eq!(cp3.phrases[g].len(), n, "{g}");
        }
        for g in cp3.phrases.keys() {
            assert!(cp3.groups.contains_key(g), "{g}");
        }
        let g = &cp3.groups;
        assert_eq!(g["finishWinner"], Group { now: false, priority: 0.0, silence: 0.0, summit_silence: None, life: 8.0 });
        assert_eq!(g["finalLap"], Group { now: false, priority: 3.0, silence: 0.5, summit_silence: None, life: 8.0 });
        assert_eq!(g["summitHold"], Group { now: false, priority: 16.0, silence: 14.0, summit_silence: None, life: 3.0 });
        assert_eq!(g["dragRedLight"], Group { now: false, priority: 1.0, silence: 0.0, summit_silence: None, life: 8.0 });
        assert_eq!(g["move"], retail.groups["move"]);
    }

    #[test]
    fn cp3_silence_is_60_percent() {
        let mut retail = CommentaryQueue::new(false, &commentary_tables(false));
        for _ in 0..10 {
            retail.tick(0.25, false);
        }
        retail.add("pass", vec![1, 2], PhraseCtx::default());
        assert_eq!(retail.tick(0.5, false), None);
        assert_eq!(retail.tick(0.75, false), None);
        let mut q = CommentaryQueue::new(false, &commentary_tables(true));
        for _ in 0..10 {
            q.tick(0.25, false);
        }
        q.add("pass", vec![1, 2], PhraseCtx::default());
        assert_eq!(q.tick(0.5, false), None);
        assert_eq!(q.tick(0.75, false).map(|s| s.group), Some("pass"));
    }

    #[test]
    fn numbers() {
        assert_eq!(
            parse_spec("(<<1>> STAGE5.WAV <<2>> SECONDS.WAV"),
            vec![Token::Name { variant: '(', arg: 1 }, Token::Wav("STAGE5.WAV".into()), Token::Number { arg: 2 }, Token::Wav("SECONDS.WAV".into())]
        );
        assert_eq!(number_clip(17), Some("SEVENTEE.WAV"));
        let mut picker = PhrasePicker::new(rand(0.0), &commentary_tables(true));
        let ctx = PhraseCtx { numbers: vec![(2, 20)], ..Default::default() };
        assert_eq!(picker.pick("dragPrestageTime", &[1], &ctx).unwrap().numbers, [(2, 20)]);
    }
}

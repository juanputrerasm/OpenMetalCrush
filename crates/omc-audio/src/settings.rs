//! What the sound reads of the settings (OpenMTM2 `src/app/settings.js`: `sound` and the sound switches).
//!
//! These carry the fields the sound reads, with OpenMTM2's defaults; `From<&omc_rules::settings::Settings>` fills them
//! from the player's settings.

/// The mixer's volumes (`settings.sound`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Volumes {
    pub master: f64,
    pub effects: f64,
    pub music: f64,
    pub muted: bool,
    /// Community Patch 3's "Commentary from Center" (`[Sound] centreCommentary`).
    pub centre_commentary: bool,
}

impl Default for Volumes {
    fn default() -> Self {
        Volumes { master: 1.0, effects: 1.0, music: 0.8, muted: false, centre_commentary: true }
    }
}

/// The sound's switches.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundSettings {
    pub volumes: Volumes,
    pub file_preference: omc_rules::settings::SoundPreference,
    /// The menus play SOUND\SPLASH.WAV from MUSIC.POD.
    pub menu_music: bool,
    /// MONSTER.INI kookyHorn: three horns instead of one.
    pub kooky_horn: bool,
    /// MTM1's skid sounds.
    pub mtm1_sounds: bool,
    /// The trucks' own engine sounds, where a `.TR2` names any.
    pub truck_engine_sounds: bool,
    /// Community Patch 3: computer trucks high in the air may honk, or whoop, 6 to 10 times less often.
    pub ai_horn: bool,
    pub ai_yeehaw: bool,
    pub ai_sfx_reduce: bool,
    /// The announcer's voice (MONSTER.INI commentaryFlag), its line of text, CP3's announcer, truck names in the text.
    pub commentary: bool,
    pub text_commentary: bool,
    pub cp3_commentary: bool,
    pub commentary_truck_names: bool,
    /// The game's start videos at launch, and a win, lose or other video after a race.
    pub intro_videos: bool,
    pub result_videos: bool,
}

impl Default for SoundSettings {
    fn default() -> Self {
        SoundSettings {
            volumes: Volumes::default(),
            file_preference: Default::default(),
            menu_music: true,
            kooky_horn: false,
            mtm1_sounds: false,
            truck_engine_sounds: true,
            ai_horn: true,
            ai_yeehaw: true,
            ai_sfx_reduce: false,
            commentary: true,
            text_commentary: false,
            cp3_commentary: false,
            commentary_truck_names: false,
            intro_videos: true,
            result_videos: true,
        }
    }
}

impl SoundSettings {
    pub fn air_calls(&self) -> omc_rules::air_calls::AirCallSwitches {
        omc_rules::air_calls::AirCallSwitches { horn: self.ai_horn, yeehaw: self.ai_yeehaw, reduce: self.ai_sfx_reduce }
    }
}

impl From<&omc_rules::settings::Settings> for SoundSettings {
    fn from(s: &omc_rules::settings::Settings) -> Self {
        SoundSettings {
            volumes: Volumes { master: s.sound.master, effects: s.sound.effects, music: s.sound.music, muted: s.sound.muted, centre_commentary: s.sound.centre_commentary },
            file_preference: s.sound.file_preference,
            menu_music: s.menu_music,
            kooky_horn: s.kooky_horn,
            mtm1_sounds: s.mtm1_sounds,
            truck_engine_sounds: s.truck_engine_sounds,
            ai_horn: s.ai_horn,
            ai_yeehaw: s.ai_yee_haw,
            ai_sfx_reduce: s.ai_sfx_reduce,
            commentary: s.commentary,
            text_commentary: s.text_commentary,
            cp3_commentary: s.cp3_commentary,
            commentary_truck_names: s.commentary_truck_names,
            intro_videos: s.intro_videos,
            result_videos: s.result_videos,
        }
    }
}

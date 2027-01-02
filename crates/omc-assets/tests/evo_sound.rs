// All original assets come from local installations.
use omc_assets::{
    addons::file_game,
    install::{mount_file, mount_install},
    palette::PaletteResolver,
    pod_set::PodSet,
    sounds::{evo2_engine_sounds, sound, sound_with_preference},
};
use std::path::PathBuf;
#[test]
fn separate_banks() {
    let Some(e) = std::env::var_os("OMC_EVO2_SOUND") else { return };
    let Some(m) = std::env::var_os("OMC_MTM_SOUND") else { return };
    let (e, m) = (PathBuf::from(e), PathBuf::from(m));
    assert_eq!(file_game(&e), None);
    let mtm = || mount_file(&m, "SOUND.POD").unwrap();
    let baseline = PodSet::new(vec![mtm()]);
    let evo_baseline = PodSet::new(vec![mount_file(&e, "EVO.POD").unwrap()]);

    for reverse in [false, true] {
        let mut banks = vec![mtm(), mount_file(&e, if reverse { "SOUND.POD" } else { "myEffects.pod" }).unwrap()];
        if reverse {
            banks.reverse();
        }
        let all = PodSet::new(banks);
        for view in [all.clone(), all.scoped("EVO2"), all.prefer_game("EVO1")] {
            for n in ["2NDGEAR", "3RDGEAR", "STARTIDL", "M1-2-M2", "ACCEL3B"] {
                let stock = sound(&baseline, n, false).unwrap().0.bytes;
                assert_eq!(sound(&view, n, false).unwrap().0.bytes, stock);
                if n.ends_with("GEAR") {
                    let evo = sound(&view, &format!("EV2_{n}"), false).unwrap().0.bytes;
                    println!("{n} original {} EVO {}", stock.len(), evo.len());
                    assert_eq!(evo, sound(&evo_baseline, &format!("EV2_{n}"), false).unwrap().0.bytes);
                }
            }
            for name in [
                "1000RPM",
                "2000RPM",
                "4000RPM",
                "SKID-C1",
                "SKID_01",
                "SPINDIR2",
                "GROUND_LOW",
                "GROUND_SNOW2",
                "WIND",
                "HIT-METAL1",
                "HIT-METAL2",
                "SUSPENSION_03",
                "SUSPENSION_03_1",
                "DRIVE-BRIDGE",
                "TRUCK-HORN",
                "WATER-WADING_01",
                "WATER_SPLASH_01",
                "RAIN4",
            ] {
                let key = format!("EV2_{name}");
                // Some equivalent MTM clips can serve as fallbacks.
                let (data, klp) = sound(&view, &key, false).unwrap_or_else(|| panic!("{key}"));
                assert_eq!(data.format, "wav");
                assert!(data.bytes.len() > 44 && klp.is_none());
            }
        }
    }
}
#[test]
fn vehicle_selection() {
    let Some(root) = std::env::var_os("OMC_EVO_SOUND_INSTALL") else { return };
    let install = mount_install(std::path::Path::new(&root)).unwrap();
    assert!(install.warnings.is_empty(), "{:?}", install.warnings);
    let v = &install.pods;
    let pal = PaletteResolver::new(v, "MTM2", None);
    let cat = omc_assets::catalog::build_catalog(v);
    let files: Vec<_> = cat.trucks.iter().filter(|t| t.file.starts_with("EVO")).map(|t| t.file.clone()).collect();
    assert!(!files.is_empty());
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    for chunk in files.chunks(6) {
        for (id, b) in omc_assets::truck::build_trucks(v, chunk, &pal) {
            let own = b.unwrap().render.engine_sounds;
            let mut own = own.unwrap_or_else(|| panic!("{id}"));
            for (_, stem) in own.all() {
                assert!(stem.as_deref().is_some_and(|s| s.starts_with("EV2_")));
            }
            *counts.entry(own.idle.unwrap()).or_insert(0usize) += 1;
        }
    }
    println!("{} vehicles, banks {counts:?}", files.len());
    assert_eq!(counts.values().sum::<usize>(), files.len());
}

struct LocalAudio(PodSet);
impl omc_audio::mixer::SampleSource for LocalAudio {
    fn sound(&self, name: &str, only: bool) -> Option<omc_audio::mixer::SoundFile> {
        let (s, klp) = sound(&self.0, name, only)?;
        Some(omc_audio::mixer::SoundFile { bytes: s.bytes, format: s.format, source_rate: s.source_rate, klp })
    }
    fn module(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
}

#[test]
fn native_mixer() {
    use omc_audio::{
        engine::Audio,
        mixer::Mixer,
        truck::{TruckAudio, TruckAudioOptions, TruckFrame},
    };
    use omc_rules::sound_model::{TireSound, TruckSound};
    let Some(root) = std::env::var_os("OMC_EVO_SOUND_INSTALL") else { return };
    let v = mount_install(std::path::Path::new(&root)).unwrap().pods;
    let pal = PaletteResolver::new(&v, "MTM2", None);
    let tr = omc_assets::truck::build_trucks(&v, &["EVO2:JWS4.TRK".into()], &pal).pop().unwrap().1.unwrap();
    let selected = tr.render.engine_sounds.as_ref().unwrap();
    let (idle, run) = (selected.idle.clone().unwrap(), selected.run.clone().unwrap());
    let mut audio = Audio::mock(Box::new(LocalAudio(v)), Default::default());
    for n in [
        "EV2_2NDGEAR",
        "2NDGEAR",
        "EV2_3RDGEAR",
        "3RDGEAR",
        "EV2_1000RPM",
        "EV2_2000RPM",
        "EV2_4000RPM",
        "EV2_SKID-C1",
        "EV2_SKID_01",
        "EV2_GROUND_SNOW2",
        "EV2_WATER-WADING_01",
        "EV2_WATER_SPLASH_01",
        "EV2_DRIVE-BRIDGE",
        "EV2_RAIN4",
        "EV2_THUNDR9B",
        "EV2_TRUCK-HORN",
        "EV2_HIT-METAL1",
        "EV2_HIT-METAL2",
        "EV2_SUSPENSION_03",
        "EV2_SUSPENSION_03_1",
    ] {
        assert!(audio.has_sample(n), "{n}");
    }
    let mut t = TruckAudio::new(2, 0, TruckAudioOptions::default(), 7).with_engine_sounds(vec![tr.render.engine_sounds, None]);
    let mut s = TruckSound {
        rpm: 2300.,
        speed: 70.,
        forward: 70.,
        gear: 4,
        tires: [TireSound { on_ground: true, surface: 200, lateral: 0.99, grip: 1000., force: [0.; 3], spin: 0. }; 4],
        ..Default::default()
    };
    for step in 0..120 {
        s.rpm = 800. + step as f64 * 35.;
        if step == 119 {
            s.gear = 5;
        }
        let f = TruckFrame { sound: Some(s), ..Default::default() };
        t.update(&mut audio, 1. / 60., &[f.clone(), f], [0.; 3], Some(10.), false);
        audio.pump_mock(1. / 60.);
    }
    let log = audio.trace();
    println!("{log}");
    for clip in
        [idle.as_str(), run.as_str(), "STARTIDL", "EV2_WIND", "EV2_GROUND_LOW", "EV2_SPINDIR2", "SKID-D", "EV2_2NDGEAR", " 2NDGEAR", "loops lost 0"]
    {
        assert!(log.contains(clip), "{clip}");
    }
    t.dispose(&mut audio);
}

#[test]
fn construction_junction() {
    let Some(root) = std::env::var_os("OMC_EVO_SOUND_INSTALL") else { return };
    let v = mount_install(std::path::Path::new(&root)).unwrap().pods;
    if v.find("WORLD/CON2.SIT").is_none() {
        return;
    }
    let build = omc_assets::track::build_track(&v, "WORLD/CON2.SIT", &Default::default()).unwrap();
    let hits = build.sim.boxes.iter().filter_map(|b| b.hit_sound.as_deref()).collect::<Vec<_>>();
    println!("Construction Junction: {} hits, {} emitters", hits.len(), build.sounds.objects.len());
    assert!(hits.contains(&"COCONE"));
    assert!(build.sounds.objects.iter().any(|e| e.sound.starts_with("EV2_COMACHN")));
}

/// Run with locally supplied stock (or stock-inventory equivalent) and
/// enhanced EVO2 banks, plus the original EVO1 archive. No assets in Git.
#[test]
fn stock_and_enhanced_evo2_banks_play_with_mtm() {
    use omc_audio::{engine::Audio, mixer::Mixer, truck::{TruckAudio, TruckAudioOptions, TruckFrame}};
    use omc_rules::sound_model::{TireSound, TruckSound};
    let (Some(stock), Some(extra), Some(evo1), Some(mtm)) = (
        std::env::var_os("OMC_EVO2_STOCK_SOUND"),
        std::env::var_os("OMC_EVO2_SOUND"),
        std::env::var_os("OMC_EVO1_SOUND"),
        std::env::var_os("OMC_MTM_SOUND"),
    ) else { return };
    let (stock, extra, evo1, mtm) = (PathBuf::from(stock), PathBuf::from(extra), PathBuf::from(evo1), PathBuf::from(mtm));
    // An EVO1 bank has several shared effect names, but not the numbered EVO2 RPM loops.
    let v1 = PodSet::new(vec![mount_file(&evo1, "SOUND.POD").unwrap()]);
    assert_eq!(file_game(&evo1), None);
    assert!(sound(&v1, "EV2_SKID_01", false).is_some());

    let baseline = PodSet::new(vec![mount_file(&mtm, "SOUND.POD").unwrap()]);

    let stock_gear = sound(&baseline, "2NDGEAR", false).unwrap().0.bytes;
    for (path, enhanced) in [(&stock, false), (&extra, true)] {
        assert_eq!(file_game(path), None);
        for reverse in [false, true] {
            let mut mounts = vec![mount_file(&mtm, "SOUND.POD").unwrap(), mount_file(path, "any-name.POD").unwrap()];
            if reverse { mounts.reverse(); }
            let vfs = PodSet::new(mounts);

            assert_eq!(sound(&vfs, "2NDGEAR", false).unwrap().0.bytes, stock_gear);
            assert_eq!(sound_with_preference(&vfs, "EV2_2NDGEAR", false, omc_rules::settings::SoundPreference::Mtm).unwrap().0.bytes, stock_gear);
            assert_ne!(sound_with_preference(&vfs, "2NDGEAR", false, omc_rules::settings::SoundPreference::Evo).unwrap().0.bytes, stock_gear);
            let mut banks = Vec::new();
            let mut expected = Vec::new();
            for (kind, enhanced_low) in [(3, "EV2_I4_1000"), (6, "EV2_V6_1000"), (7, "EV2_V6_1000"), (8, "EV2_V8_1000")] {
                let bank = evo2_engine_sounds(&vfs, kind).unwrap();
                let low = if enhanced { enhanced_low } else { "EV2_1000RPM" };
                assert_eq!(bank.idle.as_deref(), Some(low));
                expected.push(low);
                banks.push(Some(bank));
            }
            banks.push(None); // mixed MTM vehicle
            let mut audio = Audio::mock(Box::new(LocalAudio(vfs)), Default::default());
            for name in ["EV2_1000RPM", "EV2_2000RPM", "EV2_4000RPM", "EV2_SKID_01", "EV2_SPINDIR2", "EV2_SUSPENSION_03", "EV2_2NDGEAR", "2NDGEAR", "STARTIDL"] {
                assert!(audio.has_sample(name), "{name}");
            }
            let mut trucks = TruckAudio::new(5, 0, TruckAudioOptions::default(), 7).with_engine_sounds(banks);
            let mut s = TruckSound { rpm: 800., speed: 70., forward: 70., gear: 4,
                tires: [TireSound { on_ground: true, surface: 200, lateral: 0.99, grip: 1000., force: [0.; 3], spin: 0. }; 4],
                ..Default::default() };
            for step in 0..120 {
                s.rpm = 800. + step as f64 * 35.;
                if step == 119 { s.gear = 5; }
                let f = TruckFrame { sound: Some(s), ..Default::default() };
                trucks.update(&mut audio, 1. / 60., &vec![f; 5], [0.; 3], Some(10.), false);
                audio.pump_mock(1. / 60.);
            }
            let log = audio.trace();
            for key in expected.into_iter().chain(["STARTIDL", "EV2_SPINDIR2", "EV2_2NDGEAR", " 2NDGEAR", "loops lost 0"]) {
                assert!(log.contains(key), "{key}");
            }
            if !enhanced {
                for key in ["EV2_2000RPM", "EV2_4000RPM"] { assert!(log.contains(key), "{key}"); }
            }
            trucks.dispose(&mut audio);
            println!("enhanced={enhanced} reverse={reverse}: stock isolation and mixer passed");
        }
    }
}

//! Exercise actual game initialization, input and physics dispatch.
use omc_sim::{session::Keys, Session, StepInput};
use omc_rules::settings::{Settings,Physics,resolve_physics,Differential};

#[test]
fn persistence_and_selection() {
    assert_eq!(omc_rules::settings::PHYSICS_MODELS.last().unwrap().id,Physics::Simulation);
    let mut s=Settings::default();
    s.physics=Physics::Simulation;
    let mut tune = s.vehicle_tune("BIGFOOT.TRK");
    tune.mtm.diff[0]=Differential::Open;
    tune.mtm.preload[1]=1750.;
    s.save_vehicle_tune("BIGFOOT.TRK", tune.clone());
    let saved=Settings::from_json(&s.to_json());
    assert_eq!(saved.physics,Physics::Simulation);
    assert_eq!(saved.vehicle_tune("BIGFOOT.TRK"),tune);
    assert_eq!(resolve_physics(saved.physics,Some("TRUCK.TRK"),Some("EVO2")),Physics::Simulation);
    assert_eq!(resolve_physics(saved.physics,Some("EVO2:CAR.TRK"),Some("MTM2")),Physics::Evo2);
    let mut cfg=tune.mtm;
    cfg.power=50000.;
    cfg.preload[0]= -40.;
    let safe=cfg.bounded();
    assert_eq!(safe.power,1600.);
    assert_eq!(safe.preload[0],50.);
}
#[test]
fn route_modes() {
    for mode in ["stock","simulation","network","stunts","evo2","cpr","autopilot"] {
        let rules=match mode {"evo2"|"cpr"=>mode,_=>"omtm2"};
        let mut init:omc_sim::init::SessionInit=serde_json::from_value(serde_json::json!({
            "heights":vec![50u8;65536],"clr":vec![0u16;65536],"textureValues":vec![0;64],
            "rules":rules,"weather":0,"difficulty":1,"autoShift":true,
            "crazy":{"wheelie":true,"fiveSpeed":true,"nos":true,"supercharger":true},
            "mtmPhysicsEnhancements":true,"mtmHandbrake":true,
            "stuntMode":mode=="stunts",
            "trucks":[{"truck":{},"start":{"pos":[500,110,500],"heading":0},"autopilot":mode=="autopilot"}]
        })).unwrap();
        if !matches!(mode,"stock"|"stunts") {init.simulation_setup=Some(Default::default());}
        if mode=="network" {init.net=Some(omc_sim::init::NetInit{policy:Some("cp4".into()),authority:None});}
        let mut s=Session::new(init).unwrap();
        assert_eq!(s.world.simulation_setup.is_some(),mode=="simulation");
        if mode=="network" {continue;}
        let hz=(1./s.world.step).round() as usize;
        for tick in 0..hz*9 {
            let mut input=StepInput{keys:Some(Keys{accelerate:tick>=hz,nitrous:true,..Default::default()}),..Default::default()};
            s.step(&mut input);
        }
        let t=&s.trucks[0];
        println!("{mode} hz {hz} mph {:.2} rpm {:.2} gear {} mass {}",t.state.bvel[2]*60./88.,t.state.rpm,t.state.controls.gear,t.params.weight_lb);
        assert_eq!(t.state.wheel_torque.is_some(),mode=="simulation");
        if mode=="simulation" {
            assert_eq!(t.params.weight_lb,12000.);
            assert_eq!(t.state.controls.gear,6);
            assert!(t.state.bvel[2]>45.);
        }
        if mode=="stock" {assert_eq!(t.params.weight_lb,10000.);}
    }
}

#[test]
fn simulation_handbrake_input() {
    for center in [Differential::Locked,Differential::Open,Differential::Limited] {
        let mut init:omc_sim::init::SessionInit=serde_json::from_value(serde_json::json!({
            "heights":vec![50u8;65536],"clr":vec![0u16;65536],"textureValues":vec![0;64],
            "rules":"omtm2","weather":0,"difficulty":1,"autoShift":true,"mtmHandbrake":true,
            "trucks":[{"truck":{},"start":{"pos":[500,110,500],"heading":0}}]
        })).unwrap();
        let mut setup=omc_rules::settings::SimSetup::default();
        setup.diff[1]=center;
        init.simulation_setup=Some(setup);
        let mut s=Session::new(init).unwrap();
        let hz=(1./s.world.step).round() as usize;
        for tick in 0..hz*7 {
            let mut input=StepInput{keys:Some(Keys{accelerate:tick>=hz*2,handbrake:tick<hz*6,..Default::default()}),..Default::default()};
            s.step(&mut input);
            if tick==hz*6-1 {
                let t=&s.trucks[0].state;
                println!("session {center:?} rpm {} wheels {:?} gear {}",t.rpm,t.tires.map(|v|v.spin*60./std::f64::consts::TAU),t.controls.gear);
                assert!(t.controls.handbrake);
                assert!(t.tires[2..].iter().all(|w|w.spin.abs()<0.1));
                if center==Differential::Locked {assert!((t.rpm-setup.stall).abs()<50.);}
                else {assert!(t.tires[..2].iter().all(|w|w.spin>1.));}
            }
        }
        assert!(s.trucks[0].state.bvel[2]>5.);
    }
}

#[test]
fn transfer_gear_isolation() {
    fn run(garage:f64,sim:Option<f64>)->Vec<(f64,f64,i32)> {
        let mut init:omc_sim::init::SessionInit=serde_json::from_value(serde_json::json!({
            "heights":vec![50u8;65536],"clr":vec![0u16;65536],"textureValues":vec![0;64],
            "rules":"omtm2","weather":0,"difficulty":1,"autoShift":true,
            "trucks":[{"truck":{},"setup":{"transferSetting":garage},"start":{"pos":[500,110,500],"heading":0}}]
        })).unwrap();
        init.simulation_setup=sim.map(|r|{let mut cfg=omc_rules::settings::SimSetup::default();cfg.final_ratio=r;cfg});
        let mut s=Session::new(init).unwrap();
        let hz=(1./s.world.step).round() as usize;
        let mut trace=Vec::new();
        for tick in 0..hz*9 {
            let mut input=StepInput{keys:Some(Keys{accelerate:tick>=hz,..Default::default()}),..Default::default()};
            s.step(&mut input);
            let t=&s.trucks[0].state;
            trace.push((t.bvel[2],t.rpm,t.controls.gear));
        }
        println!("Garage {garage} sim {sim:?} effective stock ratio {} mph {:.3}",s.trucks[0].params.transfer_ratio,trace.last().unwrap().0*60./88.);
        trace
    }
    let base=run(600.,Some(25.));
    assert_eq!(base,run(2000.,Some(25.)));
    assert_ne!(base,run(600.,Some(32.)));
    assert_ne!(run(600.,None),run(2000.,None));
    for gear in 4..=6 {assert!(base.iter().any(|t|t.2==gear));}
}

#[test]
fn simulation_geometry_does_not_change_stock() {
    assert_eq!(resolve_physics(Physics::Simulation, Some("MTM1:TRUCK.TRK"), None), Physics::Simulation);
    for sim in [true,false] {
        let mut init: omc_sim::init::SessionInit = serde_json::from_value(serde_json::json!({
            "heights":vec![50u8;65536],"clr":vec![0u16;65536],"textureValues":vec![0;64],
            "rules":"omtm2","weather":0,"difficulty":1,"autoShift":true,
            "trucks":[{"truck":{"anchors":[[4,-4,7],[-4,-4,7],[4,-4,-6],[-4,-4,-6]]},
            "start":{"pos":[500,110,500],"heading":0},"autopilot":false}]
        })).unwrap();
        if sim {init.simulation_setup=Some(Default::default());}
        let s=Session::new(init).unwrap();
        let p=&s.trucks[0].params;
        assert_eq!(p.tire_radius_ft,3.);
        assert_eq!(p.tire_width_ft,if sim {41.625/12.} else {4.});
        assert!(((p.front_axle_z-p.rear_axle_z)-if sim {13.} else {11.6}).abs()<1e-5);
    }
}

#[test]
fn separate_tunes_and_vehicle_reset() {
    let mut s=Settings::default();
    let mut t=s.vehicle_tune("EVO2:A.TRK");
    t.garage.evo.axle_ratio=0.2;
    t.transfer=Some(2);
    s.sim_low_speed_neutral=true;
    t.original_rwd=true;
    s.auto_shift=false;
    s.save_vehicle_tune("EVO2:A.TRK",t.clone());
    let mut m=s.vehicle_tune("A.TRK");
    m.mtm.power=1200.;
    m.mtm.final_ratio=28.;
    m.garage.evo.torque_split=Some(0.9);
    s.save_vehicle_tune("A.TRK",m.clone());
    let mut saved=Settings::from_json(&s.to_json());
    assert!(saved.sim_low_speed_neutral && !saved.auto_shift);
    assert_eq!(saved.vehicle_tune("evo2:a.trk"),t);
    assert_eq!(saved.vehicle_tune("EVO1:A.TRK"),Default::default());
    saved.save_vehicle_tune("EVO2:A.TRK",Default::default());
    assert_eq!(saved.vehicle_tune("EVO2:A.TRK"),Default::default());
    m.mtm.power=1580.;
    m.garage.evo.torque_split=None;
    assert_eq!(saved.vehicle_tune("A.TRK"),m);
}

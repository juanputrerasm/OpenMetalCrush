use omc_sim::{Session,StepInput,session::Keys,init::SessionInit};
fn check(base:SessionInit,evo:bool) {
    let mut speeds=Vec::new();
    for mode in ["stock","half","extra","diesel","nos","blower","all"] {
        let mut init=base.clone();
        let cfg=init.simulation_setup.get_or_insert_with(Default::default);
        let c=&mut cfg.cheats;
        c.diesel=mode=="diesel";
        c.power_pct=match mode {"half"=>50.,"extra"=>150.,_=>100.};
        c.nos=matches!(mode,"nos"|"all");
        c.supercharger=matches!(mode,"blower"|"all");
        c.coal=mode=="all";
        c.flames=mode=="all";
        let expected=c.effects();
        if evo {c.five_speed=true;}
        let mut s=Session::new(init).unwrap();
        let diesel=!evo && mode=="diesel";
        assert!(!s.world.simulation_setup.unwrap().cheats.five_speed);
        assert_eq!(s.world.simulation_setup.unwrap().cheats.diesel,diesel);
        let hz=(1./s.world.step).round() as usize;
        let mut fired=false;
        let mut peak=0.0_f64;
        for i in 0..hz*9 {
            s.step(&mut StepInput{keys:Some(Keys{accelerate:i>=hz,nitrous:i>=2*hz && i<6*hz,..Default::default()}),..Default::default()});
            let t=&s.trucks[0].state;
            assert_eq!(t.controls.crazy,expected);
            fired|=t.controls.nitrous;
            if i>=hz*6 {assert!(!t.controls.nitrous);}
            if !evo && i%hz==0 {println!("step {mode} {} mph {:.2} pitch {:.2} y {:.1}",i/hz,t.bvel[2]*60./88.,t.euler[0].to_degrees(),t.pos[1]);}
            peak=peak.max(t.rpm);
            assert!(t.rpm.is_finite() && t.bvel[2].is_finite());
            if i==hz*4 {speeds.push(t.bvel[2]);}
        }
        assert_eq!(fired,expected.nos);
        let t=&s.trucks[0].state;
        println!("evo={evo} {mode} 3s {:.1} mph 8s {:.1} peak {peak:.0} gear {}",speeds.last().unwrap()*60./88.,t.bvel[2]*60./88.,t.controls.gear-3);
        if diesel {assert!(peak<=5200.01 && peak>4200. && t.controls.gear==6);}
    }
    assert!(speeds[1]<speeds[0] && speeds[2]>speeds[0]);
    if evo {assert_eq!(speeds[0],speeds[3]);}
    assert!(speeds[4]>speeds[0] && speeds[5]>speeds[0]);
}

#[test]
fn garage_cheats() {
    let mut init:SessionInit=serde_json::from_value(serde_json::json!({
        "heights":vec![50u8;65536],"clr":vec![0u16;65536],"textureValues":vec![0;64],
        "rules":"omtm2","weather":0,"difficulty":1,"autoShift":true,
        "trucks":[{"truck":{},"start":{"pos":[500,110,500],"heading":0},"autopilot":false}]
    })).unwrap();
    if let Some(path)=std::env::var_os("OMC_MTM_TEST_CASES"){
        let truck=serde_json::from_str::<Vec<serde_json::Value>>(&std::fs::read_to_string(path).unwrap()).unwrap().remove(0);
        init.trucks[0].truck=serde_json::from_value(truck).unwrap();
    }
    check(init.clone(),false);
    let Some(root)=std::env::var_os("OMC_EVO_TEST_PODS") else {return};
    init.trucks[0].truck=serde_json::from_value(serde_json::json!({})).unwrap();
    for (game,id) in [("EVO1","CBLS24.TRK"),("EVO2","JWS4.TRK")] {
        let path=std::path::Path::new(&root).join(format!("{game}.POD"));
        if !path.exists(){continue;}
        let m=omc_assets::install::mount_file_as(&path,"TRUCK.POD",game).unwrap();
        let v=omc_assets::pod_set::PodSet::new(vec![m]);
        let b=omc_assets::foreign_truck::build_foreign_truck_render(&v,&format!("{game}:{id}")).unwrap();
        init.rules=Some(game.to_lowercase());
        init.trucks[0].truck.evo=b.sim.evo_spec;
        check(init.clone(),true);
    }
}

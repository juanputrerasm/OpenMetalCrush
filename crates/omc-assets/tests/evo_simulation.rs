use omc_sim::{Session,StepInput,session::Keys};
#[test]
fn mounted_evo_simulation() {
    let Some(root)=std::env::var_os("OMC_EVO_TEST_PODS") else {return};
    let mut count=0;
    for game in ["EVO1","EVO2"] {
        let path=std::path::Path::new(&root).join(format!("{game}.POD"));
        if !path.exists(){continue;}
        let m=omc_assets::install::mount_file_as(&path,"TRUCK.POD",game).unwrap();
        let v=omc_assets::pod_set::PodSet::new(vec![m]);
        for hit in v.scoped(game).list(&[".TRK"]) {
            let id=format!("{game}:{}",hit.path.rsplit(['/', '\\']).next().unwrap());
            let Some(b)=omc_assets::foreign_truck::build_foreign_truck_render(&v,&id) else {println!("MISSING {id}");continue;};
            let e=b.sim.evo_spec.unwrap();
            assert!(e.rated_hp>0.,"{id}");
            let (r,w)=b.sim.tire.map(|t|(t.radius_ft,t.width_ft)).unwrap_or((1.5,1.0));
            let mut init:omc_sim::init::SessionInit=serde_json::from_value(serde_json::json!({
               "heights":vec![50u8;65536],"clr":vec![0u16;65536],"textureValues":vec![0;64],
               "rules":game.to_lowercase(),"weather":0,"difficulty":1,"autoShift":true,
               "trucks":[{"truck":{"evo":e,"tire":{"radiusFt":r,"widthFt":w}},"start":{"pos":[500,105,500],"heading":0},"autopilot":false}]
            })).unwrap();
            init.simulation_setup=Some(Default::default());
            init.mtm_handbrake=Some(false); // EVO always has its own handbrake.
            if id=="EVO1:CBLS24.TRK" {
                for mode in [0,1,2,99] {
                    let mut test=init.clone();
                    test.sim_transfer=Some(mode);
                    let z=Session::new(test).unwrap();
                    assert_eq!(z.trucks[0].model.evo().unwrap().state.transfer,if mode==99 {1}else{mode});
                }
                let mut test=init.clone();
                let fwd=test.trucks[0].truck.evo.as_mut().unwrap();
                fwd.drive_type=0.;
                fwd.torque_pct=[1.,0.];
                let mut z=Session::new(test).unwrap();
                let mut peak=0.0_f64;
                for n in 0..300 {
                    z.step(&mut StepInput{keys:Some(Keys{accelerate:true,drive_mode:n==50,..Default::default()}),..Default::default()});
                    let t=z.trucks[0].state.wheel_torque.unwrap();
                    peak=peak.max(t[0][0].abs());
                    assert!(t[2][0].abs()+t[3][0].abs()<1e-6);
                }
                assert!(peak>1.);
            }
            let corrected=id.ends_with(":LRX3002.TRK") || id.ends_with(":TRAV4D2.TRK");
            assert_eq!(corrected,e.correctable_2wd,"{id}");
            if corrected {
                let mut old=init.clone();
                old.sim_original_rwd=true;
                let mut pose=Session::new(init.clone()).unwrap();
                pose.trucks[0].state.tires[0].compression=0.5;
                pose.trucks[0].state.tires[1].compression=0.1;
                let (angle,height)=pose.snapshot().axles[0];
                for (i,delta) in [0.5,0.1].into_iter().enumerate() {
                    let hub=pose.trucks[0].params.hubs[i];
                    assert!((angle.sin()*hub[0]+height-hub[1]-delta).abs()<1e-6);
                }
                let mut z=Session::new(old).unwrap();
                let mut rear_peak=0.0_f64;
                for _ in 0..120 {
                    z.step(&mut StepInput{keys:Some(Keys{accelerate:true,..Default::default()}),..Default::default()});
                    let torque=z.trucks[0].state.wheel_torque.unwrap();
                    assert!(torque[0][0].abs()+torque[1][0].abs()<1e-6);
                    rear_peak=rear_peak.max(torque[2][0].abs());
                }
                assert!(rear_peak>1.);
                assert_eq!(z.trucks[0].model.evo().unwrap().state.split,[0.,1.]);
                for limited in [false,true] {
                    let mut test=init.clone();
                    test.auto_shift=Some(false);
                    test.cp4_rules_055.low_speed_neutral=limited;
                    let mut drive=Session::new(test).unwrap();
                    drive.trucks[0].state.bvel[2]=70.;
                    drive.step(&mut StepInput{keys:Some(Keys{shift_down:true,..Default::default()}),..Default::default()});
                    assert_eq!(drive.trucks[0].state.controls.gear,if limited {4}else{3});
                }
            }
            let mut s=Session::new(init).unwrap();
            assert_eq!(s.trucks[0].params.spring,e.spring_rate);
            if s.world.simulation_setup.is_none(){println!("FALLBACK {id} {:?} {}",e.gear_ratios,e.max_gear);continue;}
            let hz=(1./s.world.step).round() as usize;
            let mut front_peak=0.0_f64;
            for tick in 0..hz*7 {
                let mut input=StepInput{keys:Some(Keys{accelerate:tick>=hz,..Keys::default()}),..Default::default()};
                s.step(&mut input);
                let b=&s.trucks[0].state;
                assert!(b.rpm.is_finite() && b.rpm<=e.redline+1. && b.bvel.iter().all(|x|x.is_finite()),"{id} {}",b.rpm);
                assert!(b.controls.gear as f64<=e.max_gear);
                if e.drive_type==0. {if let Some(t)=b.wheel_torque {front_peak=front_peak.max(t[0][0].abs());let i=if corrected {2}else{0};assert!(t[i][0].abs()<1e-6 && t[i+1][0].abs()<1e-6);}}
            }
            let t=&s.trucks[0];
            assert!(t.state.wheel_torque.is_some());
            if corrected {assert!(front_peak>1.);assert_eq!(t.model.evo().unwrap().state.split,[1.,0.]);}
            assert_eq!(t.params.weight_lb,e.dry_weight_lb+e.fuel_weight_lb+1000.);
            println!("RUN|{}|{}|{:.2}|{:.2}|{:.2}|{:.2}|{:.2}|{:.2}|{:.0}|{}|{}|{}|{}|{}|{:.2}|{}",id,b.render.name,(e.wheel_anchors[0][2]-e.wheel_anchors[2][2])*12.,(e.wheel_anchors[0][0]-e.wheel_anchors[1][0])*12.,(e.wheel_anchors[2][0]-e.wheel_anchors[3][0])*12.,24.*r,12.*w,t.params.weight_lb,e.torque_table.iter().copied().fold(0.0,f64::max),e.redline,e.max_gear-3.,e.final_drive*e.axle_ratio,e.drive_type,e.torque_pct[0],t.state.bvel[2]*60./88.,t.state.controls.gear-3);
            assert!(t.state.bvel[2]>0.,"{id}");
            for tick in 0..hz {
                let mut input=StepInput{keys:Some(Keys{drive_mode:tick==0,handbrake:tick>0,..Default::default()}),..Default::default()};
                s.step(&mut input);
            }
            let truck=&s.trucks[0];
            assert!(truck.state.controls.handbrake);
            assert_eq!(truck.model.evo().unwrap().state.transfer,if e.drive_type==0. {0} else if e.xfr_low_ratio>1.01 {2} else if e.drive_type==2. {1} else {0});
            count+=1;
        }
    }
    assert!(count>0);
}

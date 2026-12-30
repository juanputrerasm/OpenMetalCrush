use omc_sim::{Session,StepInput,session::Keys};
#[test]
fn handbrake_corner() {
    let Some(root)=std::env::var_os("OMC_EVO_TEST_PODS") else {return};
    let mut count=0;
    for game in ["EVO1","EVO2"] {
        let path=std::path::Path::new(&root).join(format!("{game}.POD"));
        if !path.exists(){continue;}
        let m=omc_assets::install::mount_file_as(&path,"TRUCK.POD",game).unwrap();
        let v=omc_assets::pod_set::PodSet::new(vec![m]);
        for hit in v.scoped(game).list(&[".TRK"]) {
            let id=format!("{game}:{}",hit.path.rsplit(['/', '\\']).next().unwrap());
            let focus=["LRX3002.TRK","TRAV4D2.TRK","CBLS2D2.TRK","LLX470.TRK","JWS4.TRK","AJWS.TRK"].contains(&id.split_once(':').unwrap().1);
            if !focus {continue;}
            let Some(b)=omc_assets::foreign_truck::build_foreign_truck_render(&v,&id) else {println!("MISSING {id}");continue;};
            let e=b.sim.evo_spec.unwrap();
            assert!(e.rated_hp>0.,"{id}");
            let (r,w)=b.sim.tire.map(|t|(t.radius_ft,t.width_ft)).unwrap_or((1.5,1.0));
            let mut init:omc_sim::init::SessionInit=serde_json::from_value(serde_json::json!({
               "heights":vec![50u8;65536],"clr":vec![0u16;65536],"textureValues":vec![0;64],
               "rules":game.to_lowercase(),"weather":0,"difficulty":1,"autoShift":true,
               "trucks":[{"truck":{"anchors":b.sim.anchors,"scrapePoints":b.sim.scrape_points,"evo":e,"tire":{"radiusFt":r,"widthFt":w}},"start":{"pos":[500,105,500],"heading":0},"autopilot":false}]
            })).unwrap();
            init.simulation_setup=Some(Default::default());
            init.mtm_handbrake=Some(false);

            let mut coast=None;
            for hand in [false,true] {
                let mut s=Session::new(init.clone()).unwrap();
                let hz=(1./s.world.step).round() as usize;
                let mut turn=None;
                let mut peak=0.0_f64;
                for n in 0..hz*15 {
                    if turn.is_none() && s.trucks[0].state.bvel[2]*60./88.>=40. {turn=Some(n);}
                    let k=turn.map_or(-1,|start|(n-start) as i32);
                    let held=hand && (15..60).contains(&k);
                    s.step(&mut StepInput{keys:Some(Keys{accelerate:n>=hz && k<0,right:k>=0 && k<60,handbrake:held,..Default::default()}),..Default::default()});
                    let t=&s.trucks[0].state;
                    let beta=t.bvel[0].atan2(t.bvel[2].abs().max(1.)).to_degrees();
                    if k>=15 && k<60 {peak=peak.max(beta.abs());}
                    if [15,24,36,48,59,80].contains(&k) {
                        println!("TURN {id} {hand} {k} speed {:.1} beta {:.1} yaw {:.1} steer {:.1} spin {:.1} {:.1} forces {:.0} {:.0} rear {:.0} {:.0} hb {}",t.bvel[2]*60./88.,beta,t.rates[2].to_degrees(),t.controls.steer.to_degrees(),t.tires[0].spin*r*60./88.,t.tires[2].spin*r*60./88.,t.tires[0].force[0],t.tires[1].force[0],t.tires[2].force[0],t.tires[3].force[0],t.controls.handbrake);
                    }
                    if k==59 {
                        let rear=(t.bvel[0]+t.rates[2]*(s.trucks[0].params.rear_axle_z-s.trucks[0].params.cg_offset[2])).atan2(t.bvel[2].abs().max(1.)).to_degrees();
                        println!("REAR {id} {hand} {rear:.2}");
                        if hand {
                            assert!(t.controls.handbrake && t.tires[2..].iter().all(|t|t.spin.abs()*r<1.),"{id}");
                            if id.ends_with("JWS4.TRK") || id.ends_with("LRX3002.TRK") || id.ends_with("LLX470.TRK") {
                                assert!(rear<coast.unwrap(),"{id}");
                            }
                        } else {coast=Some(rear);}
                    }
                    if k>=80 {break;}
                }
                assert!(turn.is_some());
                println!("BETA {id} {hand} {peak:.2}");
                count+=1;
            }
        }
    }
    assert!(count>0);
}

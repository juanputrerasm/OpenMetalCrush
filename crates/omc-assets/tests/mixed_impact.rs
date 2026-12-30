use omc_sim::Session;
use openphotex_sim::mtm2::{TruckBody,collide::truck_truck::simulation_pair};
use serde_json::json;

#[test]
fn mixed_impact() {
    let (Some(root),Some(path))=(std::env::var_os("OMC_EVO_TEST_PODS"),std::env::var_os("OMC_MTM_TEST_CASES")) else {return};
    let trucks:Vec<serde_json::Value>=serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let m=omc_assets::install::mount_file_as(&std::path::Path::new(&root).join("EVO2.POD"),"TRUCK.POD","EVO2").unwrap();
    let v=omc_assets::pod_set::PodSet::new(vec![m]);
    for car in ["JWS4.TRK","LRX3002.TRK","LLX470.TRK"] {
        let scope=v.scoped("EVO2");let id=scope.list(&[".TRK"]).into_iter().find(|h|h.path.ends_with(car)).unwrap();
        let b=omc_assets::foreign_truck::build_foreign_truck_render(&v,&format!("EVO2:{}",id.path.rsplit(['/', '\\']).next().unwrap())).unwrap().sim;
        let e=b.evo_spec.unwrap();
        let lb=e.dry_weight_lb+e.fuel_weight_lb+e.axle_weight_lb.iter().sum::<f64>();
        let tire=b.tire.unwrap();
        let evo=json!({"truck":{"evo":e,"anchors":b.anchors,"scrapePoints":b.scrape_points,"tire":{"radiusFt":tire.radius_ft,"widthFt":tire.width_ft}},"start":{"pos":[500,105,530],"heading":0}});
        let monster=json!({"truck":trucks[0],"start":{"pos":[500,107,500],"heading":0}});
        for reverse in [false,true] {
            let mut init:omc_sim::init::SessionInit=serde_json::from_value(json!({
              "heights":vec![50u8;65536],"clr":vec![0u16;65536],"textureValues":vec![0;64],
              "rules":if reverse {"evo2"}else{"omtm2"},"difficulty":1,"weather":0,
              "trucks":if reverse {[&evo,&monster]}else{[&monster,&evo]}
            })).unwrap();
            init.simulation_setup=Some(Default::default());
            let mut s=Session::new(init).unwrap();
            assert!(s.world.simulation_setup.is_some());
            for _ in 0..120 {s.step(&mut Default::default());}
            let (l,r)=s.trucks.split_at_mut(1);
            let (a,b)=(&mut l[0],&mut r[0]);
            let masses=[a.collision_mass_slug,b.collision_mass_slug];
            let i=reverse as usize;
            assert!((masses[i]/masses[1-i]-12000./lb).abs()<0.001);
            let mut hits=0;
            for x in [0.,2.,4.] {
                let mut u=a.state.clone();
                let mut v=b.state.clone();
                let mut speed=[[0.,0.,0.];2];
                speed[i][2]=55.;
                u.bvel=speed[0];v.bvel=speed[1];
                u.rates=[0.;3]; v.rates=[0.;3];
                u.matrix=[1.,0.,0.,0.,1.,0.,0.,0.,1.];v.matrix=u.matrix;
                for k in 0..180 {
                    let car_state=if reverse {&mut u}else{&mut v};
                    car_state.pos[0]=500.+x;car_state.pos[2]=524.-0.1*k as f64;
                    let (_,j)=simulation_pair(TruckBody{s:&mut u,p:&a.params},TruckBody{s:&mut v,p:&b.params},masses,&s.world.rules,s.world.world_ft);
                    if j<=0. {continue;}
                    let mut dv=[0.;2];
                    for axis in 0..3 {
                        let da=u.bvel[axis]-speed[0][axis];
                        let db=v.bvel[axis]-speed[1][axis];
                        assert!((da*masses[0]+db*masses[1]).abs()<1e-6);
                        dv[0]+=da*da;dv[1]+=db*db;
                    }
                    let mut energy=0.;
                    for (n,state,params) in [(0,&u,&a.params),(1,&v,&b.params)] {
                        for axis in 0..3 {
                            energy+=masses[n]*(state.bvel[axis].powi(2)
                                +state.rates[axis].powi(2)*params.inertia[axis]/params.mass_slug);
                        }
                    }
                    assert!(energy<=masses[i]*55.*55.+1e-6, "impact added energy");
                    assert!(dv[i]>0. && dv[1-i]>dv[i]);
                    println!("IMPACT {car} {lb} lb reverse={reverse} offset={x} ft dv {:.2} {:.2} mph",dv[i].sqrt()/1.46667,dv[1-i].sqrt()/1.46667);
                    hits+=1;
                    break;
                }
            }
            assert_eq!(hits,3,"{car} {reverse}");
            // Complete game steps, including the player's next tire solve.
            let z0=s.trucks[1-i].state.pos[2];
            let radius=s.trucks[i].params.tire_radius_ft;
            s.trucks[i].state.bvel[2]=55.;
            for w in &mut s.trucks[i].state.tires {w.spin=55./radius;}
            let mut peak=0_f64;
            for _ in 0..(1./s.world.step).round() as usize {
                s.step(&mut Default::default());
                peak=peak.max(s.trucks[1-i].state.bvel[2]);
            }
            let moved=s.trucks[1-i].state.pos[2]-z0;
            println!("SESSION {car} player_evo={reverse} moved={moved:.2} ft peak={:.1} mph",peak/1.46667);
            assert!(moved>1. && peak>1.);
        }
    }
}

//! Offline Simulation model. Units: ft, s, rad, slug, lbf.
//! Monster truck defaults are estimates. EVO supplies its own engine data.
use crate::mtm2::math::wrap_pi;
use super::{params::Mtm2TruckParams,state::Mtm2TruckState,dynamics::tire_frame};
use crate::mtm2::constants::{gear,INV_G};
use serde::{Serialize,Deserialize};
const RPM:f64=60./std::f64::consts::TAU;

#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)]
pub enum Differential { Open, Limited, Locked }

#[derive(Debug,Clone,Copy,PartialEq,Serialize,Deserialize)]
#[serde(default, rename_all="camelCase")]
pub struct Cheats {
    pub power_pct:f64,
    pub diesel:bool,
    pub five_speed:bool,
    pub nos:bool,
    pub supercharger:bool,
    pub coal:bool,
    pub flames:bool,
}
impl Default for Cheats {
    fn default()->Self {Self{power_pct:100.,diesel:false,five_speed:false,nos:false,supercharger:false,coal:false,flames:false}}
}
impl Cheats {
    pub fn effects(self)->super::controls::CrazyOptions {
        super::controls::CrazyOptions{nos:self.nos,supercharger:self.supercharger,coal:self.coal,
            flames:self.flames,five_speed:self.five_speed,}
    }
    pub fn redline(self)->f64 {if self.diesel {5200.} else {8800.}}
    pub fn gearing(self)->f64 {if self.diesel {0.6} else {1.}}
    pub fn stall_scale(self)->f64 {if self.diesel {0.7} else {1.}}
}

#[derive(Debug,Clone,Copy,PartialEq,Serialize,Deserialize)]
#[serde(default, rename_all="camelCase")]
pub struct Setup {
    pub cheats:Cheats,
    pub diff:[Differential;3],
    pub preload:[f64;3],
    pub front_pct:f64,
    pub power:f64,
    pub stall:f64,
    pub final_ratio:f64,
    pub brake_bias:f64,
    pub damping:f64,
}
impl Default for Setup {
    fn default()->Self {
        use Differential::*;
        Self {cheats:Cheats::default(),diff:[Limited,Locked,Limited],preload:[750.,1000.,1250.],front_pct:50.,
            power:1580.,stall:3500.,final_ratio:25.,brake_bias:56.,damping:1.}
    }
}
impl Setup {
    pub fn bounded(mut self)->Self {
        self.preload=self.preload.map(|x|x.clamp(50.,3500.));
        self.front_pct=self.front_pct.clamp(20.,80.);
        self.cheats.power_pct=self.cheats.power_pct.clamp(50.,150.);
        self.power=self.power.clamp(1100.,1600.);
        self.stall=self.stall.clamp(2800.,4200.);
        self.final_ratio=self.final_ratio.clamp(20.,32.);
        self.brake_bias=self.brake_bias.clamp(45.,70.);
        self.damping=self.damping.clamp(0.8,1.2);
        self
    }
    pub fn configure(&self,p:&mut Mtm2TruckParams) {
        let scale=12000./p.weight_lb;
        p.body_weight_lb*=scale;
        p.axle_weight_lb*=scale;
        p.mass_slug*=scale;
        p.weight_lb=12000.;
        p.inertia=p.inertia.map(|i|i*scale);
        p.spring=p.spring.map(|k|k*scale);
        p.damper=p.damper.map(|b|b*scale*self.damping);
        p.tire_radius_ft=66./24.;
        p.tire_width_ft=43./12.;
    }
}
fn ratio(g:i32)->f64 {
    match g {gear::FIRST=>2.46,gear::SECOND=>1.46,gear::THIRD=>1.,7=>0.80,8=>0.65,gear::REVERSE=> -2.00,_=>0.}
}
pub(super) fn shift(s:&mut Mtm2TruckState,p:&Mtm2TruckParams,cfg:&Setup,dt:f64) {
    let c=&mut s.controls;
    let before=c.gear;
    let top=if cfg.cheats.five_speed {8} else {gear::THIRD};
    s.shift_seconds=(s.shift_seconds-dt).max(0.);
    let manual=!p.auto_shift || (c.auto_override && c.shift_request!=0);
    if manual {
        let next=(before+c.shift_request.signum()).clamp(gear::PARK,top);
        if next!=gear::PARK || s.bvel[2].abs()<0.1 {c.gear=next;}
    } else if s.shift_seconds==0. {
        // C6 automatic schedule is an estimate. Read turbine speed from
        // driven shafts so wheelspin and differential speed affect shifts.
        let front=if cfg.diff[1]==Differential::Locked {0.5} else {cfg.front_pct/100.};
        let output=0.5*cfg.final_ratio*RPM*(front*(s.tires[0].spin+s.tires[1].spin)
            +(1.-front)*(s.tires[2].spin+s.tires[3].spin));
        let turbine=output*ratio(before);
        let (up,trigger,down,low)=if cfg.cheats.diesel {(4250.,4500.,1850.,2600.)} else {(7200.,7600.,3500.,4500.)};
        if (gear::FIRST..top).contains(&before) && turbine>up && s.rpm>trigger {
            c.gear+=1;
        } else if (gear::SECOND..=top).contains(&before) && turbine<down && s.rpm<low
            && output*ratio(before-1)<up {c.gear-=1;}
    }
    c.gear=c.gear.min(top);
    if c.gear!=before {s.shift_seconds=0.15;}
    c.shift_request=0;
    if c.gear==gear::PARK {c.brake_front=1.; c.brake_rear=1.;}
}
// Estimated 6.6 L competition V8. Peak torque at 2800, 1200 hp at 4200.
fn diesel_curve(rpm:f64)->f64 {
    let anchors=[(800.,520.),(1500.,1100.),(2200.,1750.),(2800.,2000.),
        (3400.,1830.),(4200.,1200.*5252./4200.),(4800.,1080.),(5200.,0.)];
    for pair in anchors.windows(2) {
        let [(a,x),(b,y)]=[pair[0],pair[1]];
        if rpm<=b {return (x+(y-x)*((rpm-a)/(b-a)).clamp(0.,1.)).min(1200.*5252./rpm.max(1.));}
    }
    0.
}
fn curve(rpm:f64)->f64 {
    let anchors=[(800.,600.),(2200.,960.),(4200.,1250.),(6500.,1140.),(8500.,1580.*5252./8500.),(8800.,0.)];
    for pair in anchors.windows(2) {
        let [(a,x),(b,y)]=[pair[0],pair[1]];
        if rpm<=b {return x+(y-x)*((rpm-a)/(b-a)).clamp(0.,1.);}
    }
    0.
}
fn limit(total:&mut f64,change:f64,cap:f64)->f64 {
    let old=*total;
    *total=(old+change).clamp(-cap,cap);
    *total-old
}
// One constraint per differential. The centre reacts against the two axle averages.
// Clutch preload is a wheel-side torque capacity. An open clutch has no reaction.
const AXES:[[f64;4];3]=[[1.,-1.,0.,0.],[0.5,0.5,-0.5,-0.5],[0.,0.,1.,-1.]];
fn differential(w:&mut [f64;4],inv:&[f64;4],j:&mut [f64;3],caps:&[f64;3]) {
    for a in [0,2,1] {
        if caps[a]==0. {continue;}
        let k=AXES[a];
        let slip=(0..4).map(|i|k[i]*w[i]).sum::<f64>();
        let den=(0..4).map(|i|k[i]*k[i]*inv[i]).sum::<f64>();
        let delta=limit(&mut j[a],-slip/den,caps[a]);
        for i in 0..4 {w[i]+=k[i]*delta*inv[i];}
    }
}
// Accumulated impulses in input-shaft units. Use the common speed at
// ideal lock to identify the power source, including coast and reverse.
// During opposing rotation either side can dissipate energy in the clutch.
fn gear_impulses(turbine:f64,road:f64,inertia:f64,wheel_inv:f64,eff:f64,cap:f64)->(f64,f64) {
    let slip=turbine-road;
    let forward=slip*(road+wheel_inv*inertia*turbine)>=0.;
    let k=if forward {eff} else {1./eff};
    let j=(slip/(1./inertia+k*wheel_inv)).clamp(-cap,cap);
    (j,k*j)
}

fn drag(w:f64)->f64 { 8.+0.65*w.abs()+0.065*w*w }
fn lateral_coefficient(a:f64)->f64 { (4.5*a).tanh() }

#[cfg(test)]
fn solve(s:&mut Mtm2TruckState,p:&Mtm2TruckParams,m:&[f64;9],cfg:&Setup,dt:f64)->([[f64;3];4],f64) {
    solve_vehicle(s,p,m,cfg,dt,None)
}

pub(super) fn solve_vehicle(s:&mut Mtm2TruckState,p:&Mtm2TruckParams,m:&[f64;9],cfg:&Setup,dt:f64,evo:Option<&crate::evo::EvoParams>)->([[f64;3];4],f64) {
    let mut result=[[0.;3];4];
    if dt<=0. {return (result,0.);}
    let c=s.controls;
    let r=p.tire_radius_ft;
    let spec=evo.map(|e| &e.spec);
    let redline=spec.map_or(cfg.cheats.redline(), |e| e.redline.max(1000.));
    let torque=|rpm:f64| match evo {
        Some(e) => {
            let torque=crate::evo::evo_torque_at(&e.spec.torque_table,rpm).max(0.)*e.torque_modifier;
            let hp=if e.spec.rated_hp>0. {e.spec.rated_hp} else {Setup::default().power};
            torque.min(hp*5252./rpm.max(1.))
        },
        None if cfg.cheats.diesel=>diesel_curve(rpm),
        None => curve(rpm)*cfg.power/1580.,
    };
    let ratio=spec.map_or_else(|| ratio(c.gear), |e| crate::evo::evo_gear_ratio(e,c.gear))*cfg.final_ratio;
    // Simulation owns the crank and turbine. Keep only physical wheels at the hubs.
    let masses=if evo.is_some() {[p.axle_weight_lb*0.2;4]} else {[700.,700.,800.,800.]};
    let inv=masses.map(|mass|1./(0.7*mass*INV_G*r*r).max(0.01));
    let front=if cfg.diff[1]==Differential::Locked {0.5} else {cfg.front_pct/100.};
    let geared=[front,front,1.-front,1.-front].map(|k|k*ratio*0.5);
    let mut shaft=s.rpm.clamp(800.,redline)/RPM;
    let scale=if evo.is_some() {(torque(cfg.stall)/1250.).clamp(0.04,1.5)} else {1.};
    let crank_i=1.8*scale;
    // Constant rotating assembly across shifts. Estimated turbine and input
    // shaft inertia, and loaded efficiency per stage, common to both families.
    let turbine_i=0.25*crank_i;
    let mut turbine=s.turbine_spin;
    let efficiency=0.96*0.97*0.95;
    let wheel_inv=(0..4).map(|i|geared[i]*geared[i]*inv[i]).sum::<f64>();
    let mut omega=s.tires.map(|t|t.spin);
    let mut drive=[0.;4];
    let mut reaction=0.;
    let mut frames = [None; 4];
    let mut grip = [0.0; 4];
    for (i, t) in s.tires.iter_mut().enumerate() {
        if t.on_ground {
            frames[i] = Some(tire_frame(m, t, if i < 2 { c.steer } else { c.rear_steer }));
            grip[i] = t.grip.max(0.0);
        }
    }

    let mut side = [0.0; 4];
    let mut long = [0.0; 4];
    let mut dv = [0.0; 2];
    let mut dyaw = 0.0;
    let n = (dt * 240.0).ceil().max(1.0) as usize;
    let h = dt / n as f64;

    let caps=std::array::from_fn(|i|match cfg.diff[i] {
        Differential::Open=>0.,Differential::Limited=>cfg.preload[i]*h,Differential::Locked=>f64::INFINITY
    });
    for sub in 0..n {
        let spin_before=omega;
        let rpm=shaft*RPM;
        let throttle=c.throttle.clamp(0.,1.);
        // Modify combustion torque only. Leave pump calibration, grip and inertia alone.
        let boost=if ratio>0. && !c.handbrake && c.brake_front==0. && c.brake_rear==0. {
            let blower=if cfg.cheats.supercharger {0.5*(rpm/(0.5*redline)).clamp(0.3,1.)} else {0.};
            let nos=if cfg.cheats.nos && c.nitrous {0.5} else {0.};
            (blower+nos).min(0.8)*((redline-rpm)/(0.06*redline)).clamp(0.,1.)
        } else {0.};
        let engine=if rpm>=redline {0.} else {
            torque(rpm)*throttle*(cfg.cheats.power_pct.clamp(50.,150.)/100.)*(1.+boost)
        };
        let losses=(rpm-800.).max(0.)*0.035*scale*(1.-throttle);
        shaft=(shaft+h*(engine-losses)/crank_i).min(redline/RPM);
        // Fluid coupling and gear clutch are separate. A shift can no
        // longer reset stored rotational energy by changing the ratio.
        let sr=(turbine/shaft).clamp(0.,1.);
        let mult=1.+0.9*(1.-sr).powi(2);
        let engagement=(1.-(s.shift_seconds-sub as f64*h)/0.15).clamp(0.,1.);
        let pump=if turbine>shaft {(turbine-shaft)*2.5} else {
            torque(cfg.stall)*(rpm/cfg.stall).powi(2)*(1.-sr.powi(12))
        };
        let capacity=if ratio==0. {0.} else {pump*h};
        let denom=1./crank_i+mult/turbine_i;
        let mut clutch=0.;
        let mut gear_j=0.;
        let mut output_j=0.;
        let shift_cap=if ratio==0. {0.} else if engagement>=1. {f64::INFINITY}
            else {2.5*torque(cfg.stall)*engagement*h};
        let mut diff=[0.;3];
        let mut brake=[0.;4];
        for i in 0..4 {
            let resistance=if evo.is_some() { drag(omega[i]*r/3.)*p.weight_lb/12000.*r/3. } else {drag(omega[i])};
            let resist=(resistance*h*inv[i]).min(omega[i].abs());
            omega[i]-=resist*omega[i].signum();
        }
        let mut tx = [0.0; 4];
        let mut ty = [0.0; 4];
        let mut lat_goal = [0.0; 4];
        for i in 0..4 {
            if let Some(f) = frames[i] {
                let angle = f.v_lat.atan2(f.v_fwd.abs().max(10.0));
                lat_goal[i] = lateral_coefficient(angle) * grip[i] * h;
            }
        }
        for _ in 0..(if c.handbrake { 32 } else { 10 }) {
            let correction=((shaft-turbine)/denom).clamp((shaft-redline/RPM)*crank_i,(shaft-800./RPM)*crank_i);
            let impulse=limit(&mut clutch,correction,capacity);
            shaft-=impulse/crank_i;
            turbine+=mult*impulse/turbine_i;
            let input=(0..4).map(|i|geared[i]*omega[i]).sum::<f64>();
            let (next,out)=gear_impulses(turbine+gear_j/turbine_i,input-output_j*wheel_inv,
                turbine_i,wheel_inv,efficiency,shift_cap);
            turbine-=(next-gear_j)/turbine_i;
            gear_j=next;
            let delta=out-output_j;
            output_j=out;
            for i in 0..4 {
                omega[i]+=geared[i]*delta*inv[i];
                let bias=cfg.brake_bias/100.;
                let pedal=if i<2 {c.brake_front*bias} else {c.brake_rear*(1.-bias)};
                // Independent rear hydraulic circuit, acting at the planetary hubs.
                // Three wet discs, both faces. Clamp lbf, wet friction coefficient
                // and effective radius (ft) are estimates. Hub reduction is fixed.
                const REAR_CAPACITY:f64=6.*24500.*0.10*0.80*6.4;
                let parking=if i>=2 && c.handbrake {if evo.is_some() {0.5*p.weight_lb*r} else {REAR_CAPACITY}} else {0.};
                let cap=((pedal*spec.map_or(0.85,|e|e.max_brake_pct*0.8)*p.weight_lb+0.018*grip[i])*r+parking)*h;
                omega[i]+=limit(&mut brake[i],-omega[i]/inv[i],cap)*inv[i];
                let Some(f) = frames[i] else { continue };
                let [x, _, z] = s.tires[i].hub;
                let arm = z * f.sd - x * f.cd;
                let side_arm = z * f.cd + x * f.sd;
                let vx = dv[0] + dyaw * z;
                let vz = dv[1] - dyaw * x;
                let slip = omega[i] * r - (f.v_fwd + vz * f.cd + vx * f.sd);
                let body_inv = 1.0 / p.mass_slug + arm * arm / p.inertia[2];
                let inv_side = 1.0 / p.mass_slug + side_arm * side_arm / p.inertia[2];
                // Static contact seeks zero relative velocity. Sliding saturates
                // at the load-dependent friction circle. The wheel receives the
                // exact opposing contact torque, including during a reversal.
                // Estimated peak-to-sliding falloff under severe longitudinal slip.
                let rolling = (omega[i]*r).abs().max(f.v_fwd.abs()).max(10.0);
                let slide=((slip.abs()/rolling-0.15)/0.85).clamp(0.,1.);
                let budget = grip[i] * h * (1.-0.35*slide);
                // At saturation the sliding force opposes the combined slip
                // vector. Even a spinning wheel can still resist side slip.
                let side_speed = f.v_lat + vx * f.cd - vz * f.sd;
                let side_demand = lateral_coefficient(side_speed.atan2(rolling)).abs();
                let long_demand = (slip.abs() * 6.0 / rolling).min(1.0);
                let combined = long_demand.hypot(side_demand).max(1.0);
                // At full sliding friction opposes contact velocity, including
                // wheel lock and wheelspin. Retain cornering stiffness near rolling.
                let rolling_share = (1.0 - (side_demand/combined).powi(2)).max(0.0).sqrt();
                let sliding_share = slip.abs() / slip.hypot(side_speed).max(1e-9);
                let available = budget * (rolling_share + slide * (sliding_share - rolling_share));
                let j = limit(&mut tx[i], slip / (body_inv + r*r*inv[i]), available);
                omega[i] -= j*r*inv[i];
                let remaining = (budget*budget - tx[i]*tx[i]).max(0.0).sqrt();
                let lat = f.v_lat + vx * f.cd - vz * f.sd + j * arm * side_arm / p.inertia[2];
                let k = limit(&mut ty[i], -lat / inv_side, remaining.min(lat_goal[i].abs()));
                dv[0] += (j * f.sd + k * f.cd) / p.mass_slug;
                dv[1] += (j * f.cd - k * f.sd) / p.mass_slug;
                dyaw += (arm * j + side_arm * k) / p.inertia[2];
            }
            differential(&mut omega,&inv,&mut diff,&caps);
        }

        for i in 0..4 {
            let torque=geared[i]*output_j+(0..3).map(|a|AXES[a][i]*diff[a]).sum::<f64>();
            drive[i]+=torque;
            // Contact moment plus the true change in wheel momentum.
            let hub_impulse=tx[i]*r+(omega[i]-spin_before[i])/inv[i];
            reaction-=hub_impulse*frames[i].map_or(1.,|f|f.cd);
            long[i] += tx[i];
            side[i] += ty[i];
            s.tires[i].angle = wrap_pi(s.tires[i].angle + omega[i] * h);
        }
    }
    s.wheel_torque = Some(std::array::from_fn(|i| [drive[i] / dt, long[i] * r / dt]));
    s.turbine_spin=turbine;
    s.rpm = shaft * RPM;
    for (i,t) in s.tires.iter_mut().enumerate() {
        t.spin = omega[i];
        if let Some(f) = frames[i] {
            let fx = long[i] / dt;
            let fy = side[i] / dt;
            t.grip = (grip[i]*grip[i] - fx*fx).max(0.0).sqrt();
            t.lateral = if t.grip > 1e-8 { fy / t.grip } else { 0.0 };
            result[i] = [fx*f.sd + fy*f.cd, 0.0, fx*f.cd - fy*f.sd];
        }
    }
    (result,reaction/dt)
}


#[cfg(test)]
mod tests {
    use super::*;
    pub(crate) struct Flat(pub(crate) i32);
    impl Mtm2Ground for Flat {
        fn height(&self,_:f64,_:f64)->f64 { 0.0 }
        fn normal(&self,_:f64,_:f64,n:&mut [f64;3]) { *n = [0.0,1.0,0.0]; }
        fn surface(&self,_:f64,_:f64,_:f64)->i32 { self.0 }
        fn water_level_ft(&self)->Option<f64>{None}
        fn weather(&self)->i32{0}
        fn ramps(&self)->&[SimRamp]{&[]}
        fn rules(&self)->Option<&Mtm2Rules>{None}
    }
    use crate::mtm2::truck::{dynamics::{StepContext,step_truck,post_step_truck},params::create_truck_params,state::create_truck_state,simulation_step::step_simulation};
    #[test]
    fn transmission_energy() {
        for a in [-700.,-10.,0.,100.,850.] {
            for b in [-900.,-100.,0.,30.,550.] {
                for inv in [0.01,1.,100.,500.] {
                    for cap in [0.,0.1,5.,f64::INFINITY] {
                        let (j,out)=gear_impulses(a,b,0.3,inv,0.96*0.97*0.95,cap);
                        let after=a-j/0.3;
                        let wheels=b+inv*out;
                        assert!(0.3*after*after+wheels*wheels/inv<=0.3*a*a+b*b/inv+1e-7);
                        if cap.is_infinite(){assert!((after-wheels).abs()<1e-8);}
                    }
                }
            }
        }
    }
    #[test]
    fn full_range() {
        let mut p=create_truck_params(&Default::default(),&Default::default());
        let mut cfg=Setup::default();
        cfg.configure(&mut p);
        let mut count=0;
        for n in 0..27 {
            cfg.diff=std::array::from_fn(|i| [Differential::Open,Differential::Limited,Differential::Locked][n/3usize.pow(i as u32)%3]);
            for g in gear::PARK..=gear::THIRD {for rpm in (800..=8800).step_by(400){for speed in [-115.,-30.,0.,30.,115.] {for pedal in [0.,0.5,1.] {
                let mut s=create_truck_state(&[0.,7.,0.],0.,g,Some(&p));
                s.rpm=rpm as f64;
                s.controls.throttle=pedal;
                let m=s.matrix;
                for (i,t) in s.tires.iter_mut().enumerate() {
                    t.spin=speed/p.tire_radius_ft+i as f64;
                    t.hub=p.hubs[i]; t.velocity=[1.,0.,speed]; t.normal=[0.,1.,0.];
                    t.grip=3000.;t.on_ground=i!=0;
                }
                let (f,_)=solve(&mut s,&p,&m,&cfg,0.01);
                assert!(s.rpm.is_finite() && s.tires.iter().all(|t|t.spin.is_finite()));
                assert!(f.iter().all(|v|v[0].hypot(v[2])<=3000.00001));
                assert_eq!(f[0],[0.;3]);
                let w=s.tires.map(|t|t.spin);
                for i in 0..3 {
                    let k=AXES[i];
                    if cfg.diff[i]==Differential::Locked {assert!((0..4).map(|j|w[j]*k[j]).sum::<f64>().abs()<1e-6);}
                }
                count+=1;
            }}}}
        }
        println!("swept {count}");
    }
    #[test]
    fn coast_and_locks() {
        for hz in [60,100,240] {
            let mut p=create_truck_params(&Default::default(),&Default::default());
            let cfg=Setup::default(); cfg.configure(&mut p);
            let mut s=create_truck_state(&[0.,7.,0.],0.,gear::NEUTRAL,Some(&p));
            let m=s.matrix;
            for t in &mut s.tires {t.spin=100./RPM;t.on_ground=false;}
            for _ in 0..10*hz {solve(&mut s,&p,&m,&cfg,1./hz as f64);}
            println!("coast hz {hz} {}",s.tires[0].spin*RPM);
            assert!(s.tires[0].spin*RPM<99. && s.tires[0].spin>0.);
        }
        for cap in [0.,10.,f64::INFINITY] {
            let mut w=[5.,-5.,0.,0.];
            differential(&mut w,&[0.1;4],&mut [0.;3],&[cap,0.,0.]);
            assert_eq!(w[0],if cap==0. {5.} else if cap==10. {4.} else {0.});
            assert_eq!(w[1],-w[0]);
        }
    }
    #[test]
    fn race_and_cost() {
        let ground=Flat(0);
        let ctx=StepContext::new(&ground,true,1,false);
        for mode in 0..3 {
            let mut p=create_truck_params(&Default::default(),&Default::default());
            let cfg=Setup::default();
            if mode!=0 {cfg.configure(&mut p);}
            p.auto_shift=mode!=2;
            let mut s=create_truck_state(&[0.,7.,0.],0.,gear::FIRST,Some(&p));
            let start=std::time::Instant::now();
            let mut peak=0.0_f64;
            for i in 0..3000 {
                if mode==2 && i==600 {s.controls.gear=gear::REVERSE;}
                if mode==2 && i==1200 {s.controls.gear=gear::FIRST;}
                s.controls.throttle=if i<200 {0.} else {1.};
                if mode==0 {step_truck(&mut s,&p,&ctx,0.01);} else {step_simulation(&mut s,&p,&ctx,0.01,&cfg);}
                post_step_truck(&mut s,&p,&ground,0.01);
                assert!(s.bvel[2].is_finite() && s.rpm.is_finite());
                peak=peak.max(s.bvel[2]*60./88.);
                if [199,399,599,999,1199,1599,2999].contains(&i) {println!("trial {mode} {i} mph {:.1} gear {} rpm {:.1} pitch {:.3}",s.bvel[2]*60./88.,s.controls.gear,s.rpm,s.matrix[5]);}
                if mode==2 && i==1199 {assert!(s.bvel[2]<0.);}
            }
            println!("cost {mode} {:.2} us/step",start.elapsed().as_secs_f64()*1e6/3000.);
            assert!(peak>15.);
        }
    }
    use crate::mtm2::{constants::Mtm2Rules, collide::ramp::SimRamp, world::ground::Mtm2Ground};
    struct Crest(f64);
    impl Mtm2Ground for Crest {
        fn height(&self,_:f64,z:f64)->f64 { self.0*z.min(0.) }
        fn normal(&self,_:f64,z:f64,n:&mut [f64;3]) {let k=if z<0.{self.0}else{0.};let c=1./k.hypot(1.); *n=[0.,c,-k*c];}
        fn surface(&self,_:f64,_:f64,_:f64)->i32 { 0 }
        fn water_level_ft(&self)->Option<f64>{None}
        fn weather(&self)->i32{0}
        fn ramps(&self)->&[SimRamp]{&[]}
        fn rules(&self)->Option<&Mtm2Rules>{None}
    }
    #[test]
    fn crest() {
        for slope in [0.4,0.6,0.8,1.] {for z in [-2.,0.,2.,4.,6.] {
            let ground=Crest(slope);
            let ctx=StepContext::new(&ground,true,1,false);
            let mut p=create_truck_params(&Default::default(),&Default::default());
            let cfg=Setup::default(); cfg.configure(&mut p);
            let mut s=create_truck_state(&[0.,5.,z],0.,gear::FIRST,Some(&p));
            s.controls.brake_front=1.;s.controls.brake_rear=1.;
            let mut lo=1e6_f64;let mut hi= -1e6_f64;
            for i in 0..600 {
                step_simulation(&mut s,&p,&ctx,1./60.,&cfg);
                post_step_truck(&mut s,&p,&ground,1./60.);
                if i>420 {lo=lo.min(s.pos[1]);hi=hi.max(s.pos[1]);}
            }
            println!("slope {slope} start {z} end {:.3} bounce {:.5}",s.pos[2],hi-lo);
            assert!(hi-lo < 0.01, "sustained oscillation at the crest");
        }}
    }
    #[test]
    fn handbrake_load() {
        for (center,ratio) in [(Differential::Locked,25.),(Differential::Open,25.),(Differential::Limited,25.),(Differential::Locked,32.)] {
            let ground=Flat(0);
            let ctx=StepContext::new(&ground,true,1,false);
            let mut p=create_truck_params(&Default::default(),&Default::default());
            let mut cfg=Setup::default(); cfg.diff[1]=center; cfg.final_ratio=ratio; cfg.configure(&mut p);
            let mut s=create_truck_state(&[0.,7.,0.],0.,gear::FIRST,Some(&p));
            for i in 0..420 {
                s.controls.handbrake=i<360;
                s.controls.throttle=if i>=120 {1.}else{0.};
                step_simulation(&mut s,&p,&ctx,1./60.,&cfg);
                post_step_truck(&mut s,&p,&ground,1./60.);
                if i==359 {
                    // With losses even 32:1 is just inside the combined rear brake capacity.
                    if ratio>25. {
                        let parking=6.*24500.*0.10*0.80*6.4;
                        for i in 2..4 {
                            let [drive,contact]=s.wheel_torque.unwrap()[i];
                            let passive=0.018*s.tires[i].grip*p.tire_radius_ft;
                            let demand=drive-contact;
                            assert!(demand>0.95*parking && demand<=parking+passive+1.0,
                                "demand {demand} parking {parking} passive {passive}");
                        }
                    }
                    assert!(s.tires[2..].iter().all(|t|t.spin.abs()<0.05));
                    if center==Differential::Locked {

                        assert!((s.rpm-cfg.stall).abs()<25.);
                        assert!(s.tires[..2].iter().all(|t|t.spin.abs()<0.05));
                    } else { assert!(s.tires[..2].iter().all(|t|t.spin>1.)); }
                }
                if i==419 {assert!(s.bvel[2]>5.);}
                if i==359 || i==419 { println!("brake {center:?} {ratio} {i} rpm {:.0} road {:.2} wheels {:?}",s.rpm,s.bvel[2],s.tires.map(|t|(t.spin*RPM).round())); }
            }
        }
    }
}

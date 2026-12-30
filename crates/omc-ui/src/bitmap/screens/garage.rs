//! The Garage, ported from OpenMTM2 `src/ui/screens/garage.js`: the tire cut and suspension as rings on the art's
//! pictures, the transfer gear as a slider (MONSTER_EXE_ANALYSIS.md 8.5). A 4x4 Evolution vehicle also has the Evo
//! garage's tread and five sliders (EVO2_PHYSICS.md 2.2). Truck selection lives on Driver Check-in.
//!
//! A CART Precision Racing car lists the setup CPR's garage holds (`cprPanel`, omc-rules `cpr_garage`), with the game's
//! own `.gar` files to load and save through the desktop's file dialogs.

use super::Screen;
use crate::bitmap::context::{MenuContext,VehicleSheet};
use crate::bitmap::draw::Image;
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, stage_label, BarAction, FrameSpec};
use crate::bitmap::ui::{colors, Align, ButtonStyle, FontKind, Skin, Ui, SOFT_SHADOW};
use omc_rules::menu_data::{evo_slider_reading, garage_summary, EVO_GARAGE_SLIDERS, EVO_TREADS};
use omc_rules::profile::{Garage as Setup, DEFAULT_EVO_GARAGE};

const TIRE_CUT_DOTS: [[f32; 2]; 3] = [[459.0, 46.0], [428.0, 94.0], [409.0, 161.0]];
// Right edges of the painted words in GARAGE.BMP. Studded has no painted label.
const CUT_ENDS: [f32; 3] = [551.0, 503.0, 478.0];
const SUSPENSION_ENDS: [f32; 3] = [514.0, 577.0, 613.0];
const STUDDED_DOT: [f32; 2] = [500.0, 160.0];
const SUSPENSION_DOTS: [[f32; 2]; 3] = [[447.0, 278.0], [492.0, 320.0], [546.0, 345.0]];
const SLIDER_RECT: [f32; 4] = [62.0, 347.0, 245.0, 21.0];
const EXTRA_RECT: [f32; 4] = [20.0, 58.0, 372.0, 258.0];
/// The slider's two ends add up to this: it runs the other way from the setting.
const TRANSFER_ENDS: f64 = 600.0 + 2000.0;
const TIRE_CUTS: [&str; 3] = ["Shallow", "Medium", "Deep"];
const SUSPENSIONS: [&str; 3] = ["Soft", "Medium", "Hard"];

/// The game a vehicle comes from, by its `<GAME>:<file>` name.
fn vehicle_game(file: Option<&str>) -> Option<String> {
    let (g, _) = file?.split_once(':')?;
    let g = g.to_uppercase();
    matches!(g.as_str(), "EVO1" | "EVO2" | "CPR").then_some(g)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GaragePage { Tuning, Specs, Cheats }

pub struct Garage {
    sheet:Option<(String,VehicleSheet)>,
    page: GaragePage,
    game: Option<String>,
    /// The vehicle's game as Driver Check-in names it ("MTM2", "MTM1", "EVO2", "CPR"...), for the modern header.
    kind: String,
}

impl Garage {
    pub fn new(ctx: &mut MenuContext) -> Garage {
        // The truck the race would take (`player_truck`: the driver's, or the first shown when its archive is gone),
        // not the stored `last_truck`, which still names a removed truck (OpenMTM2 reads `lastTruck`: OPENMTM2_BUGS.md).
        let file = ctx.player_truck();
        let game = vehicle_game(file.as_deref());
        let kind = file.as_deref().and_then(|f| ctx.catalog.truck(f)).map(super::drivers::truck_kind).or_else(|| game.clone()).unwrap_or_else(|| "MTM2".into());
        Garage { game, kind, page:GaragePage::Tuning,sheet:None }
    }
}

fn evo_value(s: &Setup, key: &str) -> Option<f64> {
    let e = &s.evo;
    match key {
        "springs" => e.springs,
        "axleRatio" => Some(e.axle_ratio),
        "brakeBalance" => Some(e.brake_balance),
        "torqueSplit" => e.torque_split,
        _ => Some(e.handling),
    }
}

fn set_evo(s: &mut Setup, key: &str, v: Option<f64>) {
    let e = &mut s.evo;
    match key {
        "springs" => e.springs = v,
        "axleRatio" => e.axle_ratio = v.unwrap_or(0.5),
        "brakeBalance" => e.brake_balance = v.unwrap_or(0.5),
        "torqueSplit" => e.torque_split = v,
        _ => e.handling = v.unwrap_or(0.5),
    }
}

/// `n` points on the left half of a circle about `centre` (a "(" from top to bottom), from `from` to `to` degrees
/// (0 to the right, counter-clockwise, y down on the stage).
fn arc(n: usize, centre: [f32; 2], radius: f32, from: f32, to: f32) -> Vec<[f32; 2]> {
    (0..n)
        .map(|i| {
            let a = (from + (to - from) * i as f32 / (n.max(2) - 1) as f32).to_radians();
            [(centre[0] + radius * a.cos()).round(), (centre[1] - radius * a.sin()).round()]
        })
        .collect()
}

/// The modern stage's Garage (OMC only, user 2026-12-14): one box headed with the vehicle's game, each setting in a
/// box of its own inside it, the transfer gear's along the bottom for every game.
const MAIN_BOX: [f32; 4] = [20.0, 58.0, 600.0, 318.0];
const LEFT_BOX: [f32; 4] = [32.0, 90.0, 282.0, 228.0];
const RIGHT_BOX: [f32; 4] = [326.0, 90.0, 282.0, 228.0];
const TRANSFER_BOX: [f32; 4] = [32.0, 326.0, 576.0, 42.0];
/// An MTM truck's rings on a half circle in their box: the centre's offset from the box's left and top, the radius.
const RING_ARC: ([f32; 2], f32) = ([160.0, 126.0], 70.0);

/// A ring: the art's own circle, lit when chosen; the modern stage draws a tick box in it.
fn ring(ui: &mut Ui, key: &str, c: [f32; 2], end: f32, on: bool, radio: Option<&Image>) -> bool {
    if ui.skin_is_classic() {
        let r = [c[0] - 12.0, c[1] - 12.0, 25.0, 25.0];
        return ui.button_art_hit(key, r, [r[0], r[1], end - r[0], r[3]], "", ButtonStyle::ToggleArt { selected: on }, true, "RADIOOFF", radio);
    }
    let r = [c[0] - 13.0, c[1] - 13.0, 26.0, 26.0];
    if on {
        ui.frame_rect([r[0] - 1.0, r[1] - 1.0, r[2] + 2.0, r[3] + 2.0], colors::GOLD);
        ui.frame_rect(r, colors::GOLD);
        ui.frame_rect([r[0] + 1.0, r[1] + 1.0, r[2] - 2.0, r[3] - 2.0], [0xf2, 0xc1, 0x4e, 140]);
    }
    ui.frame_rect([r[0] + 6.0, r[1] + 6.0, 14.0, 14.0], [0x6c, 0x7f, 0xb3, 255]);
    if on {
        ui.fill([r[0] + 7.0, r[1] + 7.0, 12.0, 12.0], colors::GOLD);
    }
    ui.button_art_hit(key, r, [r[0], r[1], end - r[0], r[3]], "", ButtonStyle::Hotspot, true, "RADIOOFF", None)
}

/// The transfer gear's slider, with its sounds.
fn transfer_slider(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup, r: [f32; 4]) {
    let mut slider = TRANSFER_ENDS - setup.transfer_setting as f64;
    let before = slider;
    if ui.skin_is_classic() {
        for (name, x, delta) in [("LEFT", r[0] - 21.0, -100.0), ("RIGHT", r[0] + r[2], 100.0)] {
            let img = ctx.art.ui_image(name);
            if ui.button_art(name, [x, r[1], 21.0, 21.0], "", ButtonStyle::Hotspot, true, "none", img.as_ref()) {
                slider = (slider + delta).clamp(600.0, 2000.0);
            }
        }
    }
    ui.slider("garage.transfer", r, 600.0, 2000.0, 100.0, &mut slider, true);
    if slider != before {
        let next = (TRANSFER_ENDS - slider) as i32;
        ctx.sounds.push((if next < setup.transfer_setting { "SLIDERUP" } else { "SLIDERDN" }, 0.65));
        setup.transfer_setting = next;
    }
}

/// The physics a setup is used under, as the Options' Physics names it.
fn physics_id(ctx: &MenuContext) -> String {
    serde_json::to_value(ctx.data.settings.physics).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

// Draw the return arrow in stage pixels so it works with either bitmap font.
fn restore(ui:&mut Ui,key:&str,x:f32,y:f32,changed:bool)->bool {
    let style=if changed {ButtonStyle::Primary} else {ButtonStyle::Normal};
    let hit=ui.button(&format!("restore.{key}"),[x,y,21.,20.],"",style,changed);
    let ink=if changed {[35,24,5,255]} else {[100,107,113,255]};
    ui.fill([x+5.,y+7.,11.,2.],ink);
    ui.fill([x+15.,y+8.,2.,7.],ink);
    ui.fill([x+8.,y+14.,8.,2.],ink);
    for i in 0..5 {
        let j=i as f32;
        ui.fill([x+4.+j,y+7.-j,1.,2.+2.*j],ink);
    }
    hit
}
fn reset_num(ui:&mut Ui,key:&str,x:f32,y:f32,value:&mut f64,base:f64) {
    let changed=(*value-base).abs()>1e-7;
    if restore(ui,key,x,y,changed) || !changed {*value=base;}
}

// Simulation tuning uses the same modern stage in either skin.
// The classic bitmap has a permanent transfer-gear label.
fn simulation_garage(ui: &mut Ui, ctx: &mut MenuContext, page:&mut GaragePage,sheet:&VehicleSheet) -> Nav {
    use omc_rules::settings::Differential;
    let out = frame(ui, ctx, &FrameSpec { title: "Garage", current: Some(BarAction::Garage), ..Default::default() });
    if let Some(a) = out.action { return Nav::Bar(a); }
    let id=ctx.player_truck().unwrap_or_default();
    let title=ctx.catalog.truck(&id).map(|t|t.name.clone()).unwrap_or_else(||id.clone());
    let evo=matches!(vehicle_game(Some(&id)).as_deref(),Some("EVO1"|"EVO2"));
    let mut tune_data=ctx.data.settings.vehicle_tune(&id);
    let original=tune_data.clone();
    let base_tune=omc_rules::settings::VehicleTune::default();
    let stock=base_tune.mtm;
    let mut cfg=tune_data.mtm.bounded();
    let mut tire=tune_data.garage.tire_cut.min(2) as usize;
    let mut spring=tune_data.garage.suspension.min(2) as usize;
    ui.panel([20.,58.,600.,342.]);
    ui.text_in(FontKind::PxBold(13),[30.,61.,292.,27.],&title,colors::GOLD,Align::Left);
    let info=|key:&str|sheet.rows.iter().find(|v|v.0==key).map_or("-",|v|v.1.as_str());
    let mut active = cfg.cheats;
    if evo {
        active.diesel = false;
        active.five_speed = false;
    }
    let modified = active != stock.cheats;
    for (tab, key, label, x) in [
        (GaragePage::Tuning, "sim.tune", "Tuning", 330.),
        (GaragePage::Specs, "sim.specs", "Specs", 426.),
        (GaragePage::Cheats, "sim.cheats", "Cheats", 522.),
    ] {
        let style=ButtonStyle::GarageTab {
            selected: *page == tab,
            modified: tab == GaragePage::Cheats && modified,
        };
        if ui.button(key,[x,62.,88.,25.],label,style,true) {
            *page=tab;
        }
    }
    if *page==GaragePage::Specs {
        let mut rows=sheet.rows.clone();
        if sheet.correctable && !tune_data.original_rwd {
            for (k,v) in &mut rows {
                if k=="Drive" {*v="FWD (corrected)".into();}
                if k=="Front / rear" {*v="100% / 0%".into();}
            }
        }
        for (col,label) in ["CHASSIS","POWERTRAIN"].iter().enumerate(){
            let x=30.+col as f32*294.;
            ui.section_box([x,94.,286.,258.]);
            ui.text(FontKind::Label,x+9.,101.,label,colors::GOLD);
            for (i,(name,value)) in rows.iter().skip(col*10).take(10).enumerate() {
                let y=122.+i as f32*22.;
                ui.text_in(FontKind::Px(12),[x+9.,y,119.,20.],name,colors::MUTED,Align::Left);
                ui.text_in(FontKind::PxBold(12),[x+129.,y,148.,20.],value,colors::WHITE,Align::Right);
            }
        }
        let note=if rows.is_empty(){"Vehicle data unavailable"}else{"Base specs before tuning   /   Tire sizes from models   /   LSD = limited slip"};
        ui.text_in(FontKind::Px(11),[30.,355.,578.,24.],note,colors::MUTED,Align::Left);
        return Nav::Stay;
    }
    if *page==GaragePage::Cheats {
        let c=&mut cfg.cheats;
        ui.section_box([30.,95.,286.,245.]);
        ui.section_box([324.,95.,286.,245.]);
        ui.text(FontKind::Label,43.,106.,"POWERTRAIN",colors::GOLD);
        ui.text(FontKind::Label,337.,106.,"BOOST & EXHAUST",colors::GOLD);
        if !evo {
            let mut engine=c.diesel as usize;
            ui.select("sim.engine",[43.,135.,232.,25.],&["Gas V8 (default)","6.6 L V8 diesel"].map(String::from),&mut engine,true);
            c.diesel=engine==1;
            if restore(ui,"engine",282.,137.,c.diesel) {c.diesel=false;}
            let mut gears=c.five_speed as usize;
            ui.select("sim.gears",[43.,169.,232.,25.],&["3-speed (default)","5-speed"].map(String::from),&mut gears,true);
            c.five_speed=gears==1;
            if restore(ui,"gears",282.,171.,c.five_speed) {c.five_speed=false;}
        } else {
            c.diesel=false;
            c.five_speed=false;
            ui.text_in(FontKind::Body,[43.,135.,232.,25.],"Original EVO engine",colors::WHITE,Align::Left);
        }
        let spec=if c.diesel {"2,000 lb-ft   /   5,200 rpm limit".into()}
            else {format!("{}   /   {}",info("Peak torque"),info("Redline"))};
        if evo {ui.text_in(FontKind::Px(11),[43.,169.,260.,20.],info("Transmission"),colors::MUTED,Align::Left);}
        ui.text(FontKind::Label,43.,201.,"Engine power",colors::TEXT);
        ui.slider("sim.power",[43.,220.,204.,23.],50.,150.,1.,&mut c.power_pct,true);
        ui.text_in(FontKind::PxBold(13),[245.,199.,58.,21.],&format!("{:.0}%",c.power_pct),colors::WHITE,Align::Right);
        reset_num(ui,"power",282.,222.,&mut c.power_pct,100.);
        for (x,label) in [(43.,"50%"),(127.,"100%"),(210.,"150%")] {
            ui.text(FontKind::Px(10),x,245.,label,colors::MUTED);
        }
        let base=if c.diesel {Some(1200.)} else {info("Engine power").split_whitespace().next().and_then(|v|v.parse::<f64>().ok())};
        if let Some(hp)=base {
            ui.text_in(FontKind::PxBold(13),[43.,270.,260.,23.],&format!("{:.0} hp before boost",hp*c.power_pct/100.),colors::WHITE,Align::Left);
        }
        ui.text(FontKind::Px(11),43.,305.,&spec,colors::MUTED);
        for (key,y,label,value,hint) in [
            ("blower",131.,"Supercharger",&mut c.supercharger,"Boost and whine build with RPM."),
            ("nos",181.,"NOS",&mut c.nos,"Hold NOS Boost while accelerating."),
            ("coal",231.,"Black smoke",&mut c.coal,"Heavy throttle produces black smoke."),
            ("flames",281.,"Exhaust flames",&mut c.flames,"Flames on gear changes and NOS.") ] {
            ui.checkbox(&format!("sim.{key}"),[337.,y,225.,23.],label,value,true);
            if restore(ui,key,578.,y+1.,*value) {*value=false;}
            ui.text(FontKind::Px(11),339.,y+24.,hint,colors::MUTED);
        }
        ui.text_in(FontKind::Px(11),[32.,361.,422.,28.],"Saved for this vehicle only. Boost stacks up to +80%.",colors::MUTED,Align::Left);
        if ui.button("sim.cheatreset",[465.,361.,145.,28.],"Reset cheats",ButtonStyle::Normal,*c!=stock.cheats) {*c=Default::default();}
        tune_data.mtm=cfg;
        if tune_data!=original {
            ctx.data.settings.save_vehicle_tune(&id,tune_data);
            ctx.data.dirty.settings=true;
        }
        return Nav::Stay;
    }
    let reset=ui.button("sim.reset",[465.,361.,145.,28.],"Reset vehicle",ButtonStyle::Normal,original!=base_tune);
    let drive=if sheet.correctable && !tune_data.original_rwd {"FWD"} else {info("Drive")};
    let engine=if cfg.cheats.diesel && !evo {"6.6 L diesel"} else {info("Engine power")};
    let summary=format!("{}   /   {}   /   {}",drive,engine,if !evo && cfg.cheats.five_speed {"5-speed"} else {info("Transmission")});
    ui.section_box([30.,92.,282.,257.]);
    ui.section_box([322.,92.,288.,257.]);
    ui.text(FontKind::Label,40.,100.,"POWERTRAIN & CHASSIS",colors::GOLD);
    ui.text(FontKind::Label,332.,100.,"DIFFERENTIALS",colors::GOLD);
    fn tune(ui:&mut Ui, y:f32, name:&str, value:&mut f64, base:f64, min:f64,max:f64,step:f64,unit:&str) {
        ui.text_in(FontKind::Small,[38.,y,92.,23.],name,colors::TEXT,Align::Left);
        ui.slider(&format!("sim.{name}"),[131.,y,84.,23.],min,max,step,value,true);
        reset_num(ui,name,284.,y+1.,value,base);
        let read=match unit {
            "ratio"=>format!("{:.2}:1",*value),
            "damping"=>format!("{:.0}%",*value*100.),
            _=>format!("{:.0}{unit}",*value),
        };
        ui.text_in(FontKind::PxBold(11),[216.,y,65.,23.],&read,colors::WHITE,Align::Right);
    }
    ui.text_in(FontKind::Body,[38.,121.,264.,23.],&summary,colors::WHITE,Align::Left);
    if evo {
        let note=if sheet.correctable {
            if tune_data.original_rwd {"Original EVO drive selected. Real 2WD is FWD."}
            else {"Corrected to FWD. EVO specifies RWD."}
        } else if sheet.modes.len()>1 {"Drive Mode switches ranges during a race."}
        else {"Fixed drive configuration"};
        ui.text_in(FontKind::Px(11),[38.,141.,265.,17.],note,colors::MUTED,Align::Left);
        ui.text_in(FontKind::Small,[38.,160.,91.,22.],"Drive mode",colors::TEXT,Align::Left);
        if sheet.correctable {
            let mut idx=tune_data.original_rwd as usize;
            if ui.select("sim.drive",[131.,160.,147.,22.],&["FWD (corrected)","RWD (EVO)"].map(String::from),&mut idx,true) {
                tune_data.original_rwd=idx==1;
            }
            if restore(ui,"drive",284.,161.,tune_data.original_rwd) {tune_data.original_rwd=false;}
        } else if !sheet.modes.is_empty() {
            let labels:Vec<_>=sheet.modes.iter().map(|m|m.1.clone()).collect();
            let mut idx=sheet.modes.iter().position(|m|Some(m.0)==tune_data.transfer).unwrap_or(0);
            if ui.select("sim.mode",[131.,160.,147.,22.],&labels,&mut idx,labels.len()>1) {
                tune_data.transfer=(idx!=0).then_some(sheet.modes[idx].0);
            }
        }
        if !sheet.correctable && sheet.modes.len()>1 {
            if restore(ui,"mode",284.,161.,tune_data.transfer.is_some()) {tune_data.transfer=None;}
        }
        let mut tread=tune_data.garage.evo.tread.min(3) as usize;
        ui.text_in(FontKind::Small,[38.,187.,91.,22.],"Tire tread",colors::TEXT,Align::Left);
        ui.select("sim.tread",[131.,187.,147.,22.],&EVO_TREADS.map(String::from),&mut tread,true);
        if restore(ui,"tread",284.,188.,tread!=DEFAULT_EVO_GARAGE.tread as usize) {tread=DEFAULT_EVO_GARAGE.tread as usize;}
        tune_data.garage.evo.tread=tread as u8;
        for (i,(key,label)) in [("springs","Suspension"),("axleRatio","Axle ratio"),("brakeBalance","Brake bias"),("handling","Handling")].iter().enumerate() {
            let y=214.+i as f32*31.;
            let v=evo_value(&tune_data.garage,key);
            let mut amount=v.unwrap_or(0.5)*100.;
            ui.text_in(FontKind::Small,[38.,y,91.,21.],label,colors::TEXT,Align::Left);
            if ui.slider(&format!("sim.{key}"),[131.,y,84.,21.],0.,100.,5.,&mut amount,true) {
                set_evo(&mut tune_data.garage,key,Some(amount/100.));
            }
            let base=evo_value(&base_tune.garage,key);
            if restore(ui,key,284.,y,evo_value(&tune_data.garage,key)!=base) {
                set_evo(&mut tune_data.garage,key,base);
            }
            let read=evo_slider_reading(key,evo_value(&tune_data.garage,key));
            ui.text_in(FontKind::PxBold(11),[216.,y,65.,21.],&read,colors::WHITE,Align::Right);
            let hint=match *key {
                "springs"=>if v.is_some(){format!("Stiff   {:.0}%   Soft",amount)}else{"Stiff                 Soft".into()},
                "axleRatio"=>"Accel.           Speed".into(),
                "brakeBalance"=>"Front               Rear".into(),
                _=>"Understeer     Oversteer".into(),
            };
            ui.text_in(FontKind::Px(10),[119.,y+17.,126.,13.],&hint,colors::MUTED,Align::Centre);
        }
    } else {
    let (a,b)=(cfg.cheats.stall_scale(),cfg.cheats.gearing());
    let (mut stall,mut ratio)=(cfg.stall*a,cfg.final_ratio*b);
    tune(ui,150.,"Converter stall",&mut stall,stock.stall*a,2800.*a,4200.*a,50.*a," rpm");
    tune(ui,179.,"Overall gearing",&mut ratio,stock.final_ratio*b,20.*b,32.*b,0.25*b,"ratio");
    if stall!=cfg.stall*a {cfg.stall=if stall==stock.stall*a {stock.stall} else {stall/a};}
    if ratio!=cfg.final_ratio*b {cfg.final_ratio=if ratio==stock.final_ratio*b {stock.final_ratio} else {ratio/b};}
    ui.text_in(FontKind::Small,[38.,201.,265.,16.],"Higher ratio gives more torque and less speed.",colors::MUTED,Align::Left);
    tune(ui,220.,"Front brake bias",&mut cfg.brake_bias,stock.brake_bias,45.,70.,1.,"%");
    tune(ui,248.,"Damping",&mut cfg.damping,stock.damping,0.8,1.2,0.01,"damping");
    for (key,y,labels,idx) in [("Tire cut",278.,TIRE_CUTS,&mut tire),("Suspension",310.,SUSPENSIONS,&mut spring)] {
        ui.text_in(FontKind::Body,[38.,y,94.,23.],key,colors::TEXT,Align::Left);
        ui.select(&format!("sim.{key}"),[135.,y,143.,23.],&labels.map(String::from),idx,true);
        if restore(ui,key,284.,y+1.,*idx!=1) {*idx=1;}
    }
    tune_data.garage.tire_cut=tire as u8;
    tune_data.garage.suspension=spring as u8;
    }
    let rear_only=drive=="RWD" || (drive=="4WD" && tune_data.transfer==Some(0) && sheet.modes.iter().any(|m|m.0==0));
    let front_only=drive=="FWD";
    let choices=[Differential::Open,Differential::Limited,Differential::Locked];
    let names=["Open","Limited slip","Locked"].map(String::from);
    for (i,label) in ["Front","Center","Rear"].iter().enumerate() {
        let y=121.+i as f32*57.;
        let inactive=(front_only && i!=0) || (rear_only && i!=2);
        if evo && (inactive || i==1 || !sheet.missing_diff[i/2]) {
            let fixed=if inactive {"Disconnected"} else if i==1 {info("Center")}
                else {match sheet.axle_diff[i/2] {0=>"Open",2=>"Limited slip 2",_=>"Limited slip 1"}};
            ui.text_in(FontKind::Body,[331.,y,88.,22.],label,colors::MUTED,Align::Left);
            ui.select(&format!("sim.diff.{i}"),[424.,y,175.,22.],&[fixed.to_owned()],&mut 0,false);
            let desc=if inactive {"No drive torque"} else if i==1 {"Determined by drive mode"} else {"Fixed by EVO vehicle file"};
            ui.text_in(FontKind::Small,[331.,y+24.,270.,21.],desc,colors::MUTED,Align::Left);
            continue;
        }
        let mut index=choices.iter().position(|v| *v==cfg.diff[i]).unwrap_or(0);
        ui.text_in(FontKind::Body,[331.,y,88.,22.],label,colors::TEXT,Align::Left);
        ui.select(&format!("sim.diff.{i}"),[424.,y,151.,22.],&names,&mut index,true);
        cfg.diff[i]=choices[index];
        if restore(ui,&format!("diff.{i}"),581.,y+1.,cfg.diff[i]!=stock.diff[i]) {cfg.diff[i]=stock.diff[i];}
        if cfg.diff[i]==Differential::Limited {
            ui.text_in(FontKind::Small,[331.,y+24.,57.,21.],"Preload",colors::MUTED,Align::Left);
            ui.slider(&format!("sim.preload.{i}"),[390.,y+24.,107.,21.],50.,3500.,50.,&mut cfg.preload[i],true);
            reset_num(ui,&format!("preload.{i}"),581.,y+24.,&mut cfg.preload[i],stock.preload[i]);
            ui.text_in(FontKind::PxBold(11),[498.,y+24.,78.,21.],&format!("{:.0} lb-ft",cfg.preload[i]),colors::WHITE,Align::Right);
        } else {
            let hint=match (i,cfg.diff[i]) {
                (1,Differential::Locked)=>"Front and rear axle speeds stay coupled.",
                (1,_)=>"Axles can turn at different speeds.",
                (_,Differential::Locked)=>"Left and right wheels turn together.",
                _=>"Left and right wheels share torque equally.",
            };
            ui.text_in(FontKind::Small,[331.,y+24.,270.,21.],hint,colors::MUTED,Align::Left);
        }
    }
    ui.text_in(FontKind::Label,[331.,288.,270.,20.],"FRONT / REAR TORQUE",colors::GOLD,Align::Left);
    if evo && (rear_only || front_only || !sheet.missing_split) {
        let pct=if front_only {100.} else if rear_only {0.} else {sheet.split};
        let gray=[128,136,145,255];
        ui.fill([332.,319.,171.,4.],[74,79,85,255]);
        ui.fill([332.+163.*(pct/100.) as f32,314.,8.,14.],gray);
        ui.text_in(FontKind::Label,[504.,309.,97.,23.],&format!("{pct:.0}% / {:.0}%",100.-pct),colors::MUTED,Align::Right);
    } else if !evo && cfg.diff[1]==Differential::Locked {
        ui.text_in(FontKind::Small,[331.,309.,270.,23.],"Locked center distributes torque by load.",colors::MUTED,Align::Left);
    } else {
        ui.slider("sim.split",[332.,309.,171.,23.],20.,80.,1.,&mut cfg.front_pct,true);
        reset_num(ui,"split",581.,310.,&mut cfg.front_pct,stock.front_pct);
        ui.text_in(FontKind::PxBold(11),[503.,309.,75.,23.],&format!("{:.0}% / {:.0}%",cfg.front_pct,100.-cfg.front_pct),colors::WHITE,Align::Right);
    }
    tune_data.mtm=cfg;
    let s=&mut ctx.data.settings;
    // Reserve the full label width plus space for the independent reset arrow.
    fn preference(ui:&mut Ui,key:&str,x:f32,y:f32,w:f32,label:&str,value:&mut bool,enabled:bool)->bool {
        #[cfg(test)]
        assert!(ui.text_width(FontKind::Body,label)<=w-44., "clipped preference {label}");
        let hit=ui.checkbox(key,[x,y,w-24.,21.],label,value,enabled);
        if enabled && restore(ui,key,x+w-22.,y,!*value) {*value=true;return true;}
        hit
    }
    let mut brake=evo || s.mtm_handbrake;
    let auto_changed=preference(ui,"sim.auto",32.,352.,190.,"Automatic gears",&mut s.auto_shift,true);
    let hud=preference(ui,"sim.monitor",237.,352.,210.,"Wheel torque (Alt+J)",&mut s.wheel_torque_hud,true);
    let brake_changed=preference(ui,"sim.brake",32.,375.,190.,"Handbrake",&mut brake,!evo);
    if brake_changed {s.mtm_handbrake=brake;}
    let mut unrestricted=!s.sim_low_speed_neutral;
    let reverse_changed=preference(ui,"sim.reverse",237.,375.,210.,"Reverse at any speed",&mut unrestricted,true);
    if reverse_changed {s.sim_low_speed_neutral=!unrestricted;}
    if reset {tune_data=Default::default();}
    let changed=tune_data!=original;
    if changed { s.save_vehicle_tune(&id,tune_data); }
    ctx.data.dirty.settings |= changed || auto_changed || hud || brake_changed || reverse_changed;
    Nav::Stay
}

impl Screen for Garage {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        use omc_rules::settings::{resolve_physics,Physics};
        if ctx.data.settings.physics==Physics::Simulation && ctx.net.game.is_none()
            && matches!(resolve_physics(Physics::Simulation,ctx.player_truck().as_deref(),None),Physics::Simulation|Physics::Evo1|Physics::Evo2) {
            let id=ctx.player_truck().unwrap_or_default();
            if self.sheet.as_ref().map(|v|&v.0)!=Some(&id) {
                self.sheet=Some((id.clone(),ctx.art.vehicle_specs(&id)));
            }
            return simulation_garage(ui,ctx,&mut self.page,&self.sheet.as_ref().unwrap().1);
        }
        let classic = ui.skin == Skin::Classic && ctx.art.ui_image("GARAGE").is_some();
        if !classic {
            return self.modern(ui, ctx);
        }
        let evo = matches!(self.game.as_deref(), Some("EVO1" | "EVO2"));
        let cut_names: &[&str] = if evo { &EVO_TREADS } else { &TIRE_CUTS };
        let cuts = if evo { [&TIRE_CUT_DOTS[..], &[STUDDED_DOT]].concat() } else { TIRE_CUT_DOTS.to_vec() };
        // The art's name boxes are 80 px, the names centred in them.
        let name_box = |c: &[f32; 2]| -> [f32; 4] { [c[0] + 16.0, c[1] - 9.0, 80.0, 18.0] };
        let mut labels: Vec<(&str, [f32; 4])> = vec![("Tire Cut", [330.0, 18.0, 120.0, 18.0])];
        labels.extend(cuts.iter().zip(cut_names).map(|(c, n)| (*n, name_box(c))));
        labels.push(("Suspension", [400.0, 230.0, 120.0, 18.0]));
        labels.extend(SUSPENSION_DOTS.iter().zip(SUSPENSIONS).map(|(c, n)| (n, name_box(c))));
        labels.push(("Transfer Gear", [44.0, 326.0, 280.0, 16.0]));
        let out = frame(ui, ctx, &FrameSpec { title: "Garage", backdrop: Some("GARAGE"), current: Some(BarAction::Garage), labels: &labels, ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        let mut setup = ctx.data.profiles.current_driver().garage.clone();
        let before = setup.clone();
        let radio = ctx.art.ui_image("RADIOBTN");
        self.cut_rings(ui, &mut setup, &cuts, &CUT_ENDS, radio.as_ref());
        for (i, c) in SUSPENSION_DOTS.iter().enumerate() {
            if ring(ui, &format!("garage.susp.{i}"), *c, SUSPENSION_ENDS[i], setup.suspension as usize == i, radio.as_ref()) {
                setup.suspension = i as u8;
            }
        }
        transfer_slider(ui, ctx, &mut setup, SLIDER_RECT);
        ui.text_in(FontKind::Px(12), [334.0, 347.0, 34.0, 21.0], &setup.transfer_setting.to_string(), [0, 255, 0, 255], Align::Left);
        // The settings box: the art's free part.
        match self.game.as_deref() {
            Some("EVO1" | "EVO2") => evo_panel(ui, ctx, &mut setup, EXTRA_RECT),
            Some("CPR") => cpr_panel(ui, ctx, &mut setup, EXTRA_RECT),
            _ => {}
        }
        ctx.data.dirty.settings |= ui.checkbox("garage.auto",[40.,370.,157.,21.],"Automatic gears",&mut ctx.data.settings.auto_shift,true);
        self.keep(ctx, setup, &before);
        Nav::Stay
    }
}

impl Garage {
    /// The tire cut's rings (an Evolution vehicle's four treads on the art).
    fn cut_rings(&self, ui: &mut Ui, setup: &mut Setup, cuts: &[[f32; 2]], ends: &[f32], radio: Option<&Image>) {
        let evo = matches!(self.game.as_deref(), Some("EVO1" | "EVO2"));
        for (i, c) in cuts.iter().enumerate() {
            let on = if evo { setup.evo.tread as usize == i } else { setup.tire_cut as usize == i };
            if ring(ui, &format!("garage.cut.{i}"), *c, ends.get(i).copied().unwrap_or(c[0] + 13.0), on, radio) {
                if evo {
                    setup.evo.tread = i as u8;
                    if i <= 2 {
                        setup.tire_cut = i as u8;
                    }
                } else {
                    setup.tire_cut = i as u8;
                }
            }
        }
    }

    fn keep(&self, ctx: &mut MenuContext, setup: Setup, before: &Setup) {
        if &setup != before {
            ctx.data.profiles.current_driver_mut().garage = setup;
            ctx.data.dirty.profiles = true;
        }
    }

    /// The modern stage (OMC only, user 2026-12-14): one box headed "<game> setup"; an MTM truck's tire cut and
    /// suspension each in a box, an Evolution vehicle's tire type and sliders, a CPR car's wings, suspension and car;
    /// the transfer gear in its own box along the bottom for all.
    fn modern(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let out = frame(ui, ctx, &FrameSpec { title: "Garage", backdrop: Some("GARAGE"), current: Some(BarAction::Garage), ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        let mut setup = ctx.data.profiles.current_driver().garage.clone();
        let before = setup.clone();
        ui.panel(MAIN_BOX);
        let header = ctx.t("<<1>> setup", &[omc_rules::menu_data::track_game_name(&self.kind)]);
        ui.text(FontKind::Bold, MAIN_BOX[0] + 12.0, MAIN_BOX[1] + 6.0, &header, colors::GOLD);
        match self.game.as_deref() {
            Some("EVO1" | "EVO2") => evo_modern(ui, ctx, &mut setup),
            Some("CPR") => cpr_modern(ui, ctx, &mut setup),
            _ => {
                // The tire cut and the suspension, each set of rings on a half circle in its box, the names following
                // it on the right.
                let ((off, radius), names_at) = (RING_ARC, |c: &[f32; 2], ui: &Ui, n: &str| [c[0] + 21.0, c[1] - 9.0, ui.text_width(FontKind::Label, &ctx.tr(n).to_uppercase()), 18.0]);
                let place = |b: [f32; 4]| arc(3, [b[0] + off[0], b[1] + off[1]], radius, 128.0, 232.0);
                let (cuts, susp) = (place(LEFT_BOX), place(RIGHT_BOX));
                ui.section_box(LEFT_BOX);
                ui.section_box(RIGHT_BOX);
                let mut labels: Vec<(&str, [f32; 4])> = vec![("Tire Cut", [LEFT_BOX[0], LEFT_BOX[1] + 6.0, LEFT_BOX[2], 18.0]), ("Suspension", [RIGHT_BOX[0], RIGHT_BOX[1] + 6.0, RIGHT_BOX[2], 18.0])];
                labels.extend(cuts.iter().zip(TIRE_CUTS).map(|(c, n)| (n, names_at(c, ui, n))));
                labels.extend(susp.iter().zip(SUSPENSIONS).map(|(c, n)| (n, names_at(c, ui, n))));
                for (text, r) in &labels {
                    stage_label(ui, ctx, text, *r);
                }
                let label_end = |r: [f32; 4]| r[0] + r[2];
                let ends: Vec<_> = cuts.iter().zip(TIRE_CUTS).map(|(c, n)| label_end(names_at(c, ui, n))).collect();
                self.cut_rings(ui, &mut setup, &cuts, &ends, None);
                for (i, c) in susp.iter().enumerate() {
                    if ring(ui, &format!("garage.susp.{i}"), *c, label_end(names_at(c, ui, SUSPENSIONS[i])), setup.suspension as usize == i, None) {
                        setup.suspension = i as u8;
                    }
                }
            }
        }
        // The transfer gear: its name, the slider, the reading.
        let t = TRANSFER_BOX;
        ui.section_box(t);
        stage_label(ui, ctx, "Transfer Gear", [t[0] + 8.0, t[1], 140.0, t[3]]);
        transfer_slider(ui, ctx, &mut setup, [t[0] + 160.0, t[1] + 10.0, 280.0, 22.0]);
        let summary = garage_summary(&setup).to_lowercase();
        ui.text_in_shadowed(FontKind::Bold, [t[0] + 450.0, t[1] + 6.0, t[2] - 458.0, 30.0], &summary, colors::WHITE, Align::Centre, SOFT_SHADOW);
        ctx.data.dirty.settings |= ui.checkbox("garage.auto",[40.,370.,157.,21.],"Automatic gears",&mut ctx.data.settings.auto_shift,true);
        self.keep(ctx, setup, &before);
        Nav::Stay
    }
}

/// A 4x4 Evolution tread: the tire cut follows it where MTM has one.
fn set_tread(setup: &mut Setup, i: usize) {
    setup.evo.tread = i as u8;
    if i <= 2 {
        setup.tire_cut = i as u8;
    }
}

fn evo_defaults(setup: &mut Setup) {
    setup.evo = DEFAULT_EVO_GARAGE;
    setup.tire_cut = setup.evo.tread.min(2);
}

/// The Evo garage's five sliders from `y` in `r`, each with its reading, its two ends and Stock where it has one.
fn evo_sliders(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup, r: [f32; 4], mut y: f32) {
    let x0 = r[0] + 10.0;
    for s in &EVO_GARAGE_SLIDERS {
        if s.key=="torqueSplit" && physics_id(ctx)=="mtmsim" {continue;}
        let v = evo_value(setup, s.key);
        ui.text(FontKind::Body, x0, y, &ctx.tr(s.label), colors::WHITE);
        ui.text(FontKind::Body, x0 + 120.0, y, &ctx.tr(&evo_slider_reading(s.key, v)), colors::GOLD);
        if s.stock && ui.button(&format!("garage.stock.{}", s.key), [r[0] + r[2] - 60.0, y - 2.0, 50.0, 16.0], &ctx.tr("Stock"), ButtonStyle::Normal, true) {
            set_evo(setup, s.key, None);
        }
        y += 16.0;
        ui.text_in(FontKind::Small, [x0, y, 70.0, 16.0], &ctx.tr(s.ends[0]), colors::MUTED, Align::Centre);
        ui.text_in(FontKind::Small, [r[0] + r[2] - 80.0, y, 70.0, 16.0], &ctx.tr(s.ends[1]), colors::MUTED, Align::Centre);
        let mut pct = (v.unwrap_or(0.5) * 100.0).round();
        if ui.slider(&format!("garage.evo.{}", s.key), [x0 + 74.0, y, r[2] - 168.0, 16.0], 0.0, 100.0, 5.0, &mut pct, true) {
            let before = v.unwrap_or(0.5);
            let next = pct / 100.0;
            ctx.sounds.push((if next < before { "SLIDERDN" } else { "SLIDERUP" }, 0.65));
            set_evo(setup, s.key, Some(next));
        }
        y += 20.0;
    }
}

/// `evoPanel`: the 4x4 Evolution garage, the tire type and the game's five sliders with their readings.
fn evo_panel(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup, r: [f32; 4]) {
    ui.panel(r);
    let (x0, mut y) = (r[0] + 10.0, r[1] + 6.0);
    ui.text(FontKind::Bold, x0, y, &ctx.tr("4x4 Evolution settings"), colors::GOLD);
    y += 18.0;
    ui.text(FontKind::Body, x0, y + 3.0, &ctx.tr("Tire Type"), colors::WHITE);
    for (i, t) in EVO_TREADS.iter().enumerate() {
        let b = [r[0] + 120.0 + i as f32 * 62.0, y, 58.0, 18.0];
        let style = if setup.evo.tread as usize == i { ButtonStyle::Primary } else { ButtonStyle::Normal };
        if ui.button(&format!("garage.tread.{i}"), b, &ctx.tr(t), style, true) {
            set_tread(setup, i);
        }
    }
    evo_sliders(ui, ctx, setup, r, y + 24.0);
    if ui.button("garage.evo.default", [x0, r[1] + r[3] - 26.0, 120.0, 20.0], &ctx.tr("Default Settings"), ButtonStyle::Normal, true) {
        evo_defaults(setup);
    }
    if !matches!(physics_id(ctx).as_str(), "auto" | "evo1" | "evo2" | "mtmsim") {
        ui.paragraph(FontKind::Small, [x0 + 128.0, r[1] + r[3] - 28.0, r[2] - 148.0, 28.0], &ctx.tr("Used when the race runs on a 4x4 Evolution physics model (Options, Physics)."), colors::MUTED);
    }
}

/// The physics note in the header's free right part (modern stage).
fn header_note(ui: &mut Ui, ctx: &MenuContext, from: f32, note: &str) {
    let r = [from, MAIN_BOX[1] + 2.0, MAIN_BOX[0] + MAIN_BOX[2] - 12.0 - from, 28.0];
    ui.paragraph(FontKind::Small, r, &ctx.tr(note), colors::MUTED);
}

/// The Evo garage on the modern stage: the tire type and Default Settings in one box, the sliders in another.
fn evo_modern(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup) {
    let tread_box = [32.0, 90.0, 576.0, 32.0];
    let slider_box = [32.0, 128.0, 576.0, 190.0];
    ui.section_box(tread_box);
    ui.section_box(slider_box);
    stage_label(ui, ctx, "Tire Type", [tread_box[0] + 8.0, tread_box[1], 100.0, tread_box[3]]);
    for (i, t) in EVO_TREADS.iter().enumerate() {
        let b = [tread_box[0] + 120.0 + i as f32 * 76.0, tread_box[1] + 6.0, 70.0, 20.0];
        let style = if setup.evo.tread as usize == i { ButtonStyle::Primary } else { ButtonStyle::Normal };
        if ui.button(&format!("garage.tread.{i}"), b, &ctx.tr(t), style, true) {
            set_tread(setup, i);
        }
    }
    let label = ctx.tr("Default Settings");
    let w = ui.text_width(FontKind::Body, &label) + 24.0;
    if physics_id(ctx)!="mtmsim" && ui.button("garage.evo.default", [tread_box[0] + tread_box[2] - 8.0 - w, tread_box[1] + 5.0, w, 22.0], &label, ButtonStyle::Normal, true) {
        evo_defaults(setup);
    }
    evo_sliders(ui, ctx, setup, slider_box, slider_box[1] + 8.0);
    if !matches!(physics_id(ctx).as_str(), "auto" | "evo1" | "evo2" | "mtmsim") {
        header_note(ui, ctx, 300.0, "Used when the race runs on a 4x4 Evolution physics model (Options, Physics).");
    }
}

/// One CPR slider row at `(x, y)`, `w` wide: its name in `cols[0]`, the slider, the reading in `cols[1]`.
#[allow(clippy::too_many_arguments)]
fn cpr_row(ui: &mut Ui, ctx: &MenuContext, s: &omc_rules::cpr_garage::CprSlider, current: &mut omc_rules::cpr_garage::CprSetup, x: f32, y: f32, w: f32, lh: f32, cols: [f32; 2]) {
    let v = (s.get)(current);
    ui.text_in(FontKind::Small, [x, y, cols[0], lh], &ctx.tr(s.label), colors::WHITE, Align::Left);
    let mut val = v;
    if ui.slider(&format!("garage.cpr.{}", s.id), [x + cols[0] + 2.0, y + 1.0, w - cols[0] - 2.0 - cols[1] - 2.0, lh - 2.0], s.min, s.max, s.step, &mut val, true) {
        (s.set)(current, val);
    }
    ui.text_in(FontKind::Small, [x + w - cols[1], y, cols[1], lh], &(s.show)((s.get)(current)), colors::GOLD, Align::Right);
}

/// The differential and the tires at `(x, y)`, `w` wide; returns the bottom. The choices in the labels' font.
fn cpr_choices(ui: &mut Ui, ctx: &MenuContext, current: &mut omc_rules::cpr_garage::CprSetup, x: f32, mut y: f32, w: f32) -> f32 {
    use omc_rules::cpr_garage::*;
    let strings = ctx.strings;
    let choice = |ui: &mut Ui, key: &str, label: &str, options: &[(f64, &str)], value: f64, y: f32| -> Option<f64> {
        ui.text_in(FontKind::Small, [x, y, 74.0, 20.0], &strings.tr(label), colors::WHITE, Align::Left);
        let labels: Vec<String> = options.iter().map(|o| strings.tr(o.1)).collect();
        let mut i = options.iter().position(|o| o.0 == value).unwrap_or(0);
        ui.select_in(key, [x + 76.0, y, w - 76.0, 20.0], &labels, &mut i, true, None, FontKind::Small).then(|| options[i].0)
    };
    if let Some(d) = choice(ui, "garage.cpr.diff", "Differential", &CPR_DIFFERENTIALS, current.differential_type, y) {
        current.differential_type = d;
    }
    y += 24.0;
    if let Some(c) = choice(ui, "garage.cpr.tires", "Tires", &CPR_COMPOUNDS, current.tire_compound[0], y) {
        current.tire_compound = [c; 4];
    }
    y + 20.0
}

/// A `.gar` the player opened becomes the car's setup.
fn cpr_take_file(ctx: &mut MenuContext, setup: &mut Setup) {
    use omc_rules::cpr_garage::*;
    if let Some(f) = ctx.take_file("cpr-gar") {
        if let Some(loaded) = cpr_setup_from_gar(&f.bytes) {
            setup.cpr = Some(cpr_setup_value(&loaded));
        }
    }
}

/// Load Settings, Save Settings and Default Settings from `x` on the row at `y`, a button that would pass `right` going
/// to the next row; returns the last row's right end. Each button as wide as its label in the buttons' own font.
#[allow(clippy::too_many_arguments)]
fn cpr_buttons(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup, current: &omc_rules::cpr_garage::CprSetup, left: f32, mut y: f32, h: f32, right: f32) -> f32 {
    use omc_rules::cpr_garage::*;
    let mut x = left;
    for (key, tag) in [("load", "Load Settings"), ("save", "Save Settings"), ("default", "Default Settings")] {
        let label = ctx.tr(tag);
        let w = ui.text_width(FontKind::Body, &label) + 20.0;
        if x > left && x + w > right {
            (x, y) = (left, y + h + 6.0);
        }
        if ui.button(&format!("garage.cpr.{key}"), [x, y, w, h], &label, ButtonStyle::Normal, true) {
            match key {
                "load" => ctx.actions.push(crate::bitmap::context::MenuAction::OpenFile { purpose: "cpr-gar", title: "Load Settings", extensions: &["gar", "GAR", "txt"] }),
                "save" => ctx.actions.push(crate::bitmap::context::MenuAction::SaveFile {
                    title: "Save Settings",
                    name: "openmtm2.gar".into(),
                    bytes: cpr_setup_to_gar(Some(current)).into_bytes(),
                    extensions: &["gar"],
                }),
                _ => setup.cpr = None,
            }
        }
        x += w + 6.0;
    }
    x
}

/// `cprPanel`: a CART Precision Racing car's setup, the parts the CPR model uses, as sliders and choices, and the
/// game's `.gar` files to load and save. Untouched, the car runs the stock setup; the first change makes it the
/// player's. Two columns, to hold in the art's free part what the page scrolls.
fn cpr_panel(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup, r: [f32; 4]) {
    use omc_rules::cpr_garage::*;
    cpr_take_file(ctx, setup);
    ui.panel(r);
    ui.text(FontKind::Bold, r[0] + 8.0, r[1] + 4.0, &ctx.tr("CART Precision Racing setup"), colors::GOLD);
    let mut current = clean_cpr_setup(setup.cpr.as_ref()).unwrap_or_else(stock_cpr_setup);
    let before = current.clone();
    let lh = 14.0;
    let col_w = (r[2] - 24.0) / 2.0;
    let mut y = [r[1] + 22.0, r[1] + 22.0];
    let mut group = "";
    for s in &CPR_GARAGE_SLIDERS {
        let c = if s.group == "Car" { 1 } else { 0 };
        let x = r[0] + 8.0 + c as f32 * (col_w + 8.0);
        if s.group != group {
            group = s.group;
            ui.text(FontKind::Small, x, y[c], &ctx.tr(group).to_uppercase(), colors::MUTED);
            y[c] += lh - 2.0;
        }
        cpr_row(ui, ctx, s, &mut current, x, y[c], col_w, lh, [74.0, 48.0]);
        y[c] += lh;
    }
    // The differential and the tires, under the car's sliders.
    cpr_choices(ui, ctx, &mut current, r[0] + 16.0 + col_w, y[1] + 4.0, col_w);
    if current != before {
        setup.cpr = Some(cpr_setup_value(&current));
    }
    // The game's setups: a `.gar` in, or the car's setup out as one; Default Settings is the stock setup again.
    let by = r[1] + r[3] - 24.0;
    let bx = cpr_buttons(ui, ctx, setup, &current, r[0] + 8.0, by, 20.0, f32::MAX);
    if !matches!(physics_id(ctx).as_str(), "auto" | "track" | "cpr") {
        ui.paragraph(
            FontKind::Small,
            [bx + 4.0, by - 4.0, r[0] + r[2] - bx - 10.0, 28.0],
            &ctx.tr("Used when the race runs on the CART Precision Racing physics model (Options, Physics)."),
            colors::MUTED,
        );
    }
}

/// The CPR garage on the modern stage: the wings, the suspension and the car each in a box, the `.gar` buttons in the
/// car's box under its choices, the physics note in the header.
fn cpr_modern(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup) {
    use omc_rules::cpr_garage::*;
    cpr_take_file(ctx, setup);
    let mut current = clean_cpr_setup(setup.cpr.as_ref()).unwrap_or_else(stock_cpr_setup);
    let before = current.clone();
    let (lh, top) = (16.0, 24.0);
    let count = |g: &str| CPR_GARAGE_SLIDERS.iter().filter(|s| s.group == g).count() as f32;
    let wings_h = top + count("Wings") * lh + 6.0;
    let boxes = [("Wings", [LEFT_BOX[0], LEFT_BOX[1], LEFT_BOX[2], wings_h]), ("Suspension", [LEFT_BOX[0], LEFT_BOX[1] + wings_h + 6.0, LEFT_BOX[2], LEFT_BOX[3] - wings_h - 6.0]), ("Car", RIGHT_BOX)];
    for (group, b) in &boxes {
        ui.section_box(*b);
        stage_label(ui, ctx, group, [b[0], b[1] + 3.0, b[2], 18.0]);
    }
    let mut bottom = 0.0;
    for (group, b) in &boxes {
        let mut y = b[1] + top;
        for s in CPR_GARAGE_SLIDERS.iter().filter(|s| s.group == *group) {
            cpr_row(ui, ctx, s, &mut current, b[0] + 10.0, y, b[2] - 20.0, lh, [104.0, 64.0]);
            y += lh;
        }
        bottom = y;
    }
    let car = RIGHT_BOX;
    let after = cpr_choices(ui, ctx, &mut current, car[0] + 10.0, bottom + 8.0, car[2] - 20.0);
    if current != before {
        setup.cpr = Some(cpr_setup_value(&current));
    }
    // The game's setups at the car box's foot: Load and Save on one row, Default Settings under them when the row
    // has no room for it.
    let (h, gap) = (22.0, 6.0);
    let y = (car[1] + car[3] - 10.0 - 2.0 * h - gap).max(after + 8.0);
    cpr_buttons(ui, ctx, setup, &current, car[0] + 10.0, y, h, car[0] + car[2] - 10.0);
    if !matches!(physics_id(ctx).as_str(), "auto" | "track" | "cpr") {
        header_note(ui, ctx, 300.0, "Used when the race runs on the CART Precision Racing physics model (Options, Physics).");
    }
}

#[cfg(test)]
mod tests {
    use super::super::net_kit::test_support::Harness;
    use super::*;
    use crate::bitmap::net::NetView;
    use omc_rules::catalog::CatalogTruck;

    fn truck(file: &str, game: Option<&str>) -> CatalogTruck {
        CatalogTruck { file: file.into(), name: file.into(), game: game.map(String::from), ..Default::default() }
    }

    #[test]
    fn garage_rings_are_silent_on_hover_and_play_the_air_tool_on_press() {
        use crate::bitmap::draw::DrawList;
        use crate::bitmap::ui::{Input, StageMap, UiState};
        for skin in [Skin::Classic, Skin::Modern] {
            for pressed in [false, true] {
                let mut state = UiState::default();
                let input = Input { pointer: Some([530.0, 46.0]), pressed, ..Default::default() };
                let mut out = DrawList::default();
                let fonts = Default::default();
                let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, StageMap::fit(640.0, 480.0), skin);
                assert_eq!(ring(&mut ui, "garage.cut.0", TIRE_CUT_DOTS[0], CUT_ENDS[0], false, None), pressed);
                ui.finish();
                assert_eq!(state.sounds, if pressed { vec![("RADIOOFF", 0.6)] } else { vec![] });
            }
        }
    }

    #[test]
    fn classic_arrows_step_the_transfer_gear_and_stop_at_the_ends() {
        use crate::bitmap::draw::DrawList;
        use crate::bitmap::ui::{Input, StageMap, UiState};
        let mut h = Harness::new();
        let mut setup = h.data.profiles.current_driver().garage.clone();
        let mut state = UiState::default();
        for (start, x, expected) in [(1500, 50.0, 1600), (1500, 318.0, 1400), (2000, 50.0, 2000), (600, 318.0, 600)] {
            setup.transfer_setting = start;
            for down in [true, false] {
                let input = Input { pointer: Some([x, 355.0]), pressed: down, down, ..Default::default() };
                let mut out = DrawList::default();
                let fonts = Default::default();
                let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, StageMap::fit(640.0, 480.0), Skin::Classic);
                h.with(&NetView::default(), |ctx| transfer_slider(&mut ui, ctx, &mut setup, SLIDER_RECT));
                ui.finish();
                assert_eq!(setup.transfer_setting, if down { start } else { expected });
            }
        }
    }

    #[test]
    fn a_removed_trucks_garage_follows_the_truck_the_race_takes() {
        let mut h = Harness::new();
        h.catalog.trucks = vec![truck("BIGFOOT.TRK", None), truck("EVO2:HUMMER.TRK", Some("EVO2"))];
        h.data.profiles.current_driver_mut().last_truck = Some("EVO2:HUMMER.TRK".into());
        let net = NetView::default();
        let (game, _) = h.with(&net, |ctx| Garage::new(ctx).game);
        assert_eq!(game.as_deref(), Some("EVO2"));
        // The Evo 2 archive is gone: the race falls back to the first truck shown, and so does the Garage.
        h.catalog.trucks.truncate(1);
        let (game, _) = h.with(&net, |ctx| Garage::new(ctx).game);
        assert_eq!(game, None);
    }

    #[test]
    fn simulation_garage_keeps_original_profile_and_ratio() {
        use crate::bitmap::{draw::DrawList, ui::{Fonts, Input, StageMap, UiState}};
        use omc_rules::settings::{Physics,Differential,Settings};
        for skin in [Skin::Modern,Skin::Classic] {
            let mut h=Harness::new();
            h.catalog.trucks=vec![truck("BIGFOOT.TRK",None)];
            let net=NetView::default();
            h.data.settings.physics=Physics::Simulation;
            let original=h.data.profiles.current_driver().garage.clone();
            let mut garage=h.with(&net,|ctx|Garage::new(ctx)).0;
            let mut state=UiState::default();
            let fonts=Fonts{system:crate::bitmap::ttf::SystemFonts::shared(),..Default::default()};
            let mut click=|h:&mut Harness,x:f32,y:f32| {
                for down in [true,false] {
                    let input=Input{pointer:Some([x,y]),pressed:down,down,..Default::default()};
                    let mut out=DrawList::default();
                    let mut ui=Ui::new(&input,&mut state,&mut out,&fonts,StageMap::fit(640.,480.),skin);
                    h.with(&net,|ctx|garage.ui(&mut ui,ctx));
                    ui.finish();
                    if h.data.settings.physics != Physics::Simulation { continue; }
                    for label in ["Tuning","Specs","Cheats"] {
                        assert!(out.texts.iter().any(|t|t==label));
                    }
                    assert!(!out.texts.iter().any(|t|t=="Back to tuning"));
                }
            };
            click(&mut h,0.,0.);
            click(&mut h,558.,74.);
            click(&mut h,103.,145.);
            click(&mut h,103.,190.);
            for y in [140.,190.,240.,290.] {click(&mut h,357.,y);}
            click(&mut h,196.,230.);
            let c=Settings::from_json(&h.data.settings.to_json()).vehicle_tune("BIGFOOT.TRK").mtm.cheats;
            assert!(c.diesel && c.coal && c.flames && c.nos && c.supercharger,"{c:?}");
            assert_eq!(c.power_pct,125.);
            click(&mut h,103.,180.);
            click(&mut h,103.,224.);
            let c=h.data.settings.vehicle_tune("BIGFOOT.TRK").mtm.cheats;
            assert!(c.five_speed && c.diesel);
            click(&mut h,292.,231.);
            click(&mut h,587.,190.);
            let c=h.data.settings.vehicle_tune("BIGFOOT.TRK").mtm.cheats;
            assert_eq!(c.power_pct,100.);
            assert!(!c.nos && c.supercharger && c.diesel && c.five_speed);
            click(&mut h,290.,180.);
            let c=h.data.settings.vehicle_tune("BIGFOOT.TRK").mtm.cheats;
            assert!(!c.five_speed && c.diesel);
            click(&mut h,290.,180.);
            assert_eq!(c,h.data.settings.vehicle_tune("BIGFOOT.TRK").mtm.cheats);
            click(&mut h,530.,362.);
            click(&mut h,370.,74.);
            assert!(h.data.settings.sim_vehicles.is_empty());
            let was_auto=h.data.settings.auto_shift;
            click(&mut h,60.,366.);
            assert_ne!(Settings::from_json(&h.data.settings.to_json()).auto_shift,was_auto);
            click(&mut h,60.,385.);
            click(&mut h,300.,385.);
            click(&mut h,300.,366.);
            let saved=Settings::from_json(&h.data.settings.to_json());
            assert!(!saved.mtm_handbrake && saved.sim_low_speed_neutral && !saved.wheel_torque_hud);
            assert!(saved.sim_vehicles.is_empty());
            click(&mut h,194.,189.);
            assert_eq!(h.data.settings.vehicle_tune("BIGFOOT.TRK").mtm.final_ratio,29.);
            assert!(h.data.dirty.settings);
            click(&mut h,500.,185.);
            click(&mut h,478.,208.);
            assert_eq!(h.data.settings.vehicle_tune("BIGFOOT.TRK").mtm.diff[1],Differential::Open);
            click(&mut h,207.,289.);
            click(&mut h,196.,309.);
            assert_eq!(h.data.settings.vehicle_tune("BIGFOOT.TRK").garage.tire_cut,0);
            click(&mut h,469.,319.);
            assert_eq!(h.data.settings.vehicle_tune("BIGFOOT.TRK").mtm.front_pct,68.);
            click(&mut h,590.,320.);
            let m=h.data.settings.vehicle_tune("BIGFOOT.TRK").mtm;
            assert_eq!(m.front_pct,50.);
            assert_eq!(m.diff[1],Differential::Open);
            click(&mut h,293.,190.);
            assert_eq!(h.data.settings.vehicle_tune("BIGFOOT.TRK").mtm.final_ratio,25.);
            click(&mut h,194.,189.);
            let restored=Settings::from_json(&h.data.settings.to_json());
            assert_eq!(restored.vehicle_tune("BIGFOOT.TRK").mtm,h.data.settings.vehicle_tune("BIGFOOT.TRK").mtm);
            assert_eq!(restored.vehicle_tune("BIGFOOT.TRK").garage.tire_cut,0);
            h.data.settings.physics=Physics::Mtm2;
            click(&mut h,246.,345.);
            assert_eq!(h.data.settings.vehicle_tune("BIGFOOT.TRK").mtm.final_ratio,29.);
            h.data.settings.physics=Physics::Simulation;
            let original_ratio=h.data.profiles.current_driver().garage.transfer_setting;
            click(&mut h,558.,74.);
            click(&mut h,103.,145.);
            click(&mut h,103.,190.);
            for y in [140.,190.,240.,290.] {click(&mut h,357.,y);}
            click(&mut h,196.,230.);
            click(&mut h,370.,74.);
            let mut other=h.data.settings.vehicle_tune("EVO2:OTHER.TRK");
            other.mtm.cheats.nos=true;
            h.data.settings.save_vehicle_tune("EVO2:OTHER.TRK",other.clone());
            assert!(h.data.settings.vehicle_tune("BIGFOOT.TRK").mtm.cheats.diesel);
            click(&mut h,530.,375.);
            let after=Settings::from_json(&h.data.settings.to_json());
            assert_eq!(after.vehicle_tune("BIGFOOT.TRK"),Default::default());
            assert_eq!(after.vehicle_tune("EVO2:OTHER.TRK"),other);
            assert_ne!(after.auto_shift,was_auto);
            assert_eq!(h.data.settings.vehicle_tune("BIGFOOT.TRK").mtm,Settings::default().vehicle_tune("BIGFOOT.TRK").mtm);
            assert_eq!(h.data.profiles.current_driver().garage.transfer_setting,original_ratio);
            assert_eq!(h.data.profiles.current_driver().garage.tire_cut,original.tire_cut);
            assert_eq!(h.data.settings.vehicle_tune("BIGFOOT.TRK").garage.suspension,1);
            let saved=Settings::from_json(&h.data.settings.to_json());
            assert_eq!(saved.vehicle_tune("BIGFOOT.TRK").garage.suspension, 1);
            assert_eq!(saved.vehicle_tune("BIGFOOT.TRK").garage.tire_cut, 1);
            assert_eq!(saved.physics, Physics::Simulation);
        }
    }

    #[test]
    fn evo_specs_and_reset_are_local() {
        use crate::bitmap::{draw::DrawList,ui::{Fonts,Input,StageMap,UiState}};
        use omc_rules::settings::Physics;
        let mut h=Harness::new();
        h.catalog.trucks=vec![truck("EVO2:TEST.TRK",Some("EVO2"))];
        h.data.profiles.current_driver_mut().last_truck=Some("EVO2:TEST.TRK".into());
        let net=NetView::default();
        h.data.settings.physics=Physics::Simulation;
        let mut garage=h.with(&net,|ctx|Garage::new(ctx)).0;
        let mut state=UiState::default();
        let fonts=Fonts{system:crate::bitmap::ttf::SystemFonts::shared(),..Default::default()};
        let mut click=|g:&mut Garage,h:&mut Harness,x:f32,y:f32| {
            for down in [true,false] {
                let input=Input{pointer:Some([x,y]),pressed:down,down,..Default::default()};
                let mut out=DrawList::default();
                let mut ui=Ui::new(&input,&mut state,&mut out,&fonts,StageMap::fit(640.,480.),Skin::Modern);
                h.with(&net,|ctx|g.ui(&mut ui,ctx));
                ui.finish();
            }
        };
        click(&mut garage,&mut h,0.,0.);
        garage.sheet.as_mut().unwrap().1.modes=vec![(1,"4WD High".into()),(2,"4WD Low".into()),(0,"2WD".into())];
        click(&mut garage,&mut h,200.,171.);
        click(&mut garage,&mut h,200.,211.);
        assert_eq!(h.data.settings.vehicle_tune("EVO2:TEST.TRK").transfer,Some(2));
        for y in [255.,286.,317.] {click(&mut garage,&mut h,209.,y);}
        let evo=h.data.settings.vehicle_tune("EVO2:TEST.TRK").garage.evo;
        assert!(evo.axle_ratio>0.5 && evo.brake_balance>0.5 && evo.handling>0.5);
        assert_eq!(evo.torque_split,None);
        click(&mut garage,&mut h,294.,256.);
        let t=h.data.settings.vehicle_tune("EVO2:TEST.TRK");
        assert_eq!(t.garage.evo.axle_ratio,0.5);
        assert_eq!(t.transfer,Some(2));
        assert!(t.garage.evo.handling>0.5);
        click(&mut garage,&mut h,293.,170.);
        assert_eq!(h.data.settings.vehicle_tune("EVO2:TEST.TRK").transfer,None);
        click(&mut garage,&mut h,196.,223.);
        assert!(h.data.settings.vehicle_tune("EVO2:TEST.TRK").garage.evo.springs.is_some());
        click(&mut garage,&mut h,295.,224.);
        assert_eq!(h.data.settings.vehicle_tune("EVO2:TEST.TRK").garage.evo.springs,None);
        click(&mut garage,&mut h,176.,198.);
        click(&mut garage,&mut h,176.,218.);
        click(&mut garage,&mut h,300.,385.);
        assert!(h.data.settings.sim_low_speed_neutral);
        h.data.settings.mtm_handbrake=false;
        click(&mut garage,&mut h,60.,385.);
        assert!(!h.data.settings.mtm_handbrake);
        garage.sheet.as_mut().unwrap().1.correctable=true;
        click(&mut garage,&mut h,200.,171.);
        click(&mut garage,&mut h,200.,211.);
        assert!(h.data.settings.vehicle_tune("EVO2:TEST.TRK").original_rwd);
        click(&mut garage,&mut h,410.,318.);
        assert_eq!(h.data.settings.vehicle_tune("EVO2:TEST.TRK").mtm.front_pct,50.);
        assert_eq!(h.data.settings.vehicle_tune("EVO2:TEST.TRK").garage.evo.tread,0);
        assert_eq!(h.data.settings.vehicle_tune("EVO1:TEST.TRK").garage.evo.tread,1);
        click(&mut garage,&mut h,558.,74.);
        click(&mut garage,&mut h,103.,145.);
        click(&mut garage,&mut h,103.,190.);
        click(&mut garage,&mut h,357.,190.);
        let c=h.data.settings.vehicle_tune("EVO2:TEST.TRK").mtm.cheats;
        assert!(c.nos && !c.diesel);
        click(&mut garage,&mut h,370.,74.);
        click(&mut garage,&mut h,465.,74.);
        assert_eq!(garage.page,GaragePage::Specs);
        click(&mut garage,&mut h,550.,74.);
        assert_eq!(garage.page,GaragePage::Cheats);
        click(&mut garage,&mut h,370.,74.);
        assert_eq!(garage.page,GaragePage::Tuning);
        click(&mut garage,&mut h,530.,375.);
        assert_eq!(h.data.settings.vehicle_tune("EVO2:TEST.TRK"),Default::default());
    }
}

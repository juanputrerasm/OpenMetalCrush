//! Race overlay for the coupled MTM drivetrain. No input or focus.
use egui::{pos2, vec2, Align2, Color32, Context, FontId, Id, LayerId, Order, Rect};

/// Solver order is FR, FL, RR, RL. Rows show drive and road lb-ft, then signed wheel RPM.
pub fn show(ctx: &Context, wheels: [[f64; 3]; 4]) {
    let screen = ctx.content_rect();
    let k = (screen.width()/720.).min(screen.height()/450.).min(1.);
    if k <= 0. { return; }
    let origin = pos2(screen.left()+14.*k, screen.center().y-84.*k);
    let at = |x,y| origin + vec2(x,y)*k;
    let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("wheel-monitor")));
    let white = Color32::from_rgb(244,248,255);
    let muted = Color32::from_rgb(177,193,210);
    let drive = Color32::from_rgb(74,228,210);
    let road = Color32::from_rgb(255,190,95);
    let line = Color32::from_rgb(59,75,92);
    let text = |x,y,align,s:&str,size:f32,color| {
        p.text(at(x,y),align,s,FontId::monospace(size*k),color);
    };
    let left = Align2::LEFT_CENTER;
    let right = Align2::RIGHT_CENTER;
    let mid = Align2::CENTER_CENTER;
    p.rect_filled(Rect::from_min_max(origin,at(284.,168.)), 7.,Color32::from_rgba_unmultiplied(9,16,25,226));
    text(11.,15.,left,"WHEEL TORQUE",14.,white);
    text(273.,15.,right,"lb-ft   ALT+J",11.,muted);
    text(73.,36.,mid,"DRIVE",12.,drive);
    text(169.,36.,mid,"ROAD",12.,road);
    text(272.,36.,right,"RPM",12.,muted);
    // Shared scale with headroom for boost. Exact numbers remain visible at any load.
    let scale = wheels.iter().flat_map(|w| [w[0].abs(),w[1].abs()]).fold(30000_f64,f64::max);
    let number = |v:f64| if v.abs()<0.5 { "0".into() } else { format!("{v:+.0}") };
    for (row,(index,label)) in [(1,"FL"),(0,"FR"),(3,"RL"),(2,"RR")].into_iter().enumerate() {
        let y = 56.+row as f32*28.;
        let [a,b,rpm] = wheels[index];
        text(10.,y,left,label,13.,white);
        for (x,val,color) in [(73.,a,drive),(169.,b,road)] {
            text(x,y,mid,&number(val),13.,color);
            let end = x+42.*(val/scale) as f32;
            p.rect_filled(Rect::from_min_max(at(x-42.,y+9.),at(x+42.,y+13.)),1.,line);
            p.rect_filled(Rect::from_min_max(at(x.min(end),y+9.),at(x.max(end),y+13.)),1.,color);
            p.line_segment([at(x,y+8.),at(x,y+14.)],(1.,white));
        }
        text(272.,y,right,&number(rpm),14.,if rpm <= -0.5 {road} else {white});
    }
}

#[test]
fn draws_signed_torque_and_rpm() {
    let ctx=Context::default();
    let mut out=ctx.run_pass(Default::default(),|ctx|{
        show(ctx,[[1200.,0.,-55.], [1200.,980.,12.], [4800.,-412.,85.], [4800.,0.,95.]]);
    });
    out.textures_delta.clear();
    assert!(out.shapes.len()>30);
}

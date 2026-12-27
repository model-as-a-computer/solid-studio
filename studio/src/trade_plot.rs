//! Map exactly the same cost/metric pairs to painting and picking. Maintain
//! a minimum chart span for a singleton or points very close to one another.
use super::*;
struct Projection {
    x: [f64; 2],
    y: [f64; 2],
    rect: [f32; 4],
}
impl Projection {
    fn range(t: &TradePlot, axis: usize) -> [f64; 2] {
        let mut lo = t.points.first().unwrap()[axis];
        let mut hi = t.points.last().unwrap()[axis];
        if lo > hi {
            std::mem::swap(&mut lo, &mut hi)
        }
        let step = if axis == 0 {
            0.01
        } else if t.axis == TradeAxis::Score {
            0.1
        } else {
            0.0001
        };
        let padding = if hi == lo {
            (0.15 * lo).max(step)
        } else {
            (0.07 * (hi - lo)).max(step)
        };
        [(lo - padding).max(0.), hi + padding]
    }
    fn new(t: &TradePlot, w: f32, h: f32) -> Self {
        Self {
            x: Self::range(t, 0),
            y: Self::range(t, 1),
            rect: [55., 31., w - 76., h - 55.],
        }
    }
    fn xy(&self, p: [f64; 2]) -> [f32; 2] {
        let [l, t, w, h] = self.rect;
        [
            l + w * ((p[0] - self.x[0]) / (self.x[1] - self.x[0])) as f32,
            t + h * ((self.y[1] - p[1]) / (self.y[1] - self.y[0])) as f32,
        ]
    }
}

impl TcoCrossoverChart {
    pub(super) fn trade_hit(&self, x: f32, y: f32, w: f32, h: f32) -> Option<usize> {
        if self.trade.points.is_empty() || y < 22. {
            return None;
        }
        let p = Projection::new(&self.trade, w, h);
        let dist = |point: &[f64; 2]| {
            let [a, b] = p.xy(*point);
            (a - x) * (a - x) + (b - y) * (b - y)
        };
        self.trade
            .points
            .iter()
            .enumerate()
            .min_by(|a, b| dist(a.1).total_cmp(&dist(b.1)))
            .filter(|(_, q)| dist(q) <= 20. * 20.)
            .map(|(i, _)| i)
    }

    pub(super) fn draw_frontier(
        &mut self,
        cx: &mut Cx2d,
        origin: [f32; 2],
        w: f32,
        h: f32,
        labels: &mut Vec<(f32, f32, String, u32, f32)>,
    ) {
        let t = std::mem::take(&mut self.trade);
        let p = Projection::new(&t, w, h);
        let [ox, oy] = origin;
        let [left, top, width, height] = p.rect;
        let (left, top) = (ox + left, oy + top);
        let disp = t.axis == TradeAxis::Displacement;
        let format_y = |y: f64| {
            if disp {
                format!("{y:.4}")
            } else {
                format!("{y:.2}")
            }
        };
        let color = if disp { 0x88c0ff } else { 0x76deb0 };
        let message = if let Some((i, q)) = t.selected.and_then(|i| t.points.get(i).map(|q| (i, q))) {
            let unit = if disp { "mm" } else { "分" };
            let limit = if disp && w >= 337. {
                t.limit_mm
                    .map(|x| format!(" · 上限 {x}"))
                    .unwrap_or_else(|| " · 分件限值".into())
            } else {
                String::new()
            };
            let price = q[0];
            format!(
                "{}/{} · ¥{price:.2} / {} {unit}{limit}",
                i + 1,
                t.points.len(),
                format_y(q[1])
            )
        } else {
            format!("{} 组 · 点击圆点预览工艺差异", t.points.len())
        };
        labels.push((ox + 11., oy + 7., message, color, 8.1));
        let ticks = if h < 120. { 1 } else { 2 };
        for i in 0..=ticks {
            let u = i as f32 / ticks as f32;
            let y = top + u * height;
            let value = p.y[1] - (p.y[1] - p.y[0]) * u as f64;
            self.draw_seg(cx, [left, y], [left + width, y], 1., hex_vec4(0x555863, 0.6));
            labels.push((ox + 7., y - 5., format_y(value), 0xb0b5c3, 7.6));
        }
        for i in 0..=ticks {
            let u = i as f32 / ticks as f32;
            let x = left + width * u;
            let price = p.x[0] + (p.x[1] - p.x[0]) * u as f64;
            self.draw_seg(cx, [x, top], [x, top + height], 1., hex_vec4(0x555863, 0.45));
            labels.push((
                (x - 20.).min(ox + w - 59.),
                top + height + 5.,
                format!("¥{price:.2}"),
                0xb0b5c3,
                7.5,
            ));
        }
        if let Some(limit) = t.limit_mm.filter(|&v| disp && v <= p.y[1] && v >= p.y[0]) {
            let y = oy + p.xy([p.x[0], limit])[1];
            self.draw_seg(cx, [left, y], [left + width, y], 1.4, hex_vec4(0xf7bc6a, 1.));
        }
        let at = |q| {
            let [x, y] = p.xy(q);
            [ox + x, oy + y]
        };
        let mut prev = None;
        let radius = if t.points.len() < 25 { 4. } else { 2.5 };
        for &point in &t.points {
            let here = at(point);
            if let Some(last) = prev {
                self.draw_seg(cx, last, here, 1.3, hex_vec4(color, 0.54));
            }
            self.draw_circle(cx, here, radius, 0., hex_vec4(color, 0.98));
            prev = Some(here);
        }
        if let Some(q) = t.selected.and_then(|i| t.points.get(i)) {
            self.draw_circle(cx, at(*q), 9., 0., hex_vec4(color, 0.26));
            self.draw_circle(cx, at(*q), 5., 1.5, hex_vec4(0xffffff, 1.));
        }
        self.trade = t;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_frontier_point_can_be_picked_even_if_there_is_only_one() {
        for points in [
            vec![[15., 0.00000013]],
            vec![[70., 2.13], [75., 1.42], [91., 0.11]],
        ] {
            let t = TradePlot {
                axis: TradeAxis::Displacement,
                points,
                ..Default::default()
            };
            let p = Projection::new(&t, 306., 124.);
            for &q in &t.points {
                let [x, y] = p.xy(q);
                assert!((55.0..=285.).contains(&x) && (31.0..=100.).contains(&y));
            }
        }
    }
}

//! "Liquid Glass" imitado no egui, seguindo "Adopting Liquid Glass" e a HIG (Materials) da Apple.
//!
//! * O vidro é só a camada de navegação/controles principais ([`glass_shapes`]): a barra do JOGAR,
//!   o botão de Ajustes, as abas e o botão do slider/interruptor enquanto é tocado.
//! * Nunca vidro sobre vidro: o que fica dentro do vidro ([`button`], [`progress`]) é preenchimento simples.
//! * A camada de conteúdo usa material padrão ([`material_card`]), sem brilho nem sombra.
//! * A receita é enxuta: fundo desfocado, um leve clareamento, refração só na beirada e uma borda de luz.
//! * Acessibilidade: "reduzir transparência" troca o vidro por uma superfície opaca e
//!   "reduzir movimento" desliga as animações.
//!
//! O egui não desfoca o que está atrás da janela. Como o fundo é nosso, geramos a imagem
//! e uma cópia desfocada, que o vidro mostra.
use eframe::egui::{
    self, Color32, CornerRadius, Pos2, Rect, Shape, Stroke, TextureId, Vec2,
    epaint::{Mesh, PathShape, PathStroke, Shadow, Vertex, WHITE_UV},
    pos2, vec2,
};
use std::{
    f32::consts::PI,
    sync::Arc,
};

const W: usize = 512;
const H: usize = 320;

#[derive(Clone)]
pub struct Backdrop {
    sharp: egui::TextureHandle,
    blur: egui::TextureHandle,
    blur_px: Arc<Vec<[f32; 3]>>,
    /// Retângulo da janela inteira neste frame (os dois mapas de textura cobrem ele).
    pub win: Rect,
    /// Quanto o vidro "acende" (1.0 = padrão); vem da configuração de transparência.
    pub opacity: f32,
    /// Acessibilidade: troca o vidro por superfícies opacas.
    pub reduce_transparency: bool,
    /// Acessibilidade: desliga animações.
    pub reduce_motion: bool,
    /// Força da refração do vidro (0 = nenhuma, 1 = máxima). Vem das Configurações.
    pub distortion: f32,
    /// só para teste: PHALANX_SLOW=10 deixa as animações 10x mais lentas (para fotografar no meio)
    slow: f32,
}

impl Backdrop {
    pub fn new(ctx: &egui::Context) -> Self {
        let (s, b, px) = make_images();
        Self {
            sharp: ctx.load_texture("bd-sharp", s, egui::TextureOptions::LINEAR),
            blur: ctx.load_texture("bd-blur", b, egui::TextureOptions::LINEAR),
            blur_px: Arc::new(px),
            win: Rect::NOTHING,
            opacity: 1.0,
            reduce_transparency: false,
            reduce_motion: false,
            distortion: 0.7,
            slow: std::env::var("PHALANX_SLOW").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0),
        }
    }

    pub fn paint_background(&self, painter: &egui::Painter) {
        painter.image(
            self.sharp.id(),
            self.win,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    /// Planeta com anel no canto superior direito, por cima do céu estrelado.
    pub fn paint_planet(&self, painter: &egui::Painter, center: Pos2, ring: bool) {
        let (hy, opacity, glow) = if ring { (0.30, 0.90, 97) } else { (0.60, 0.75, 77) };
        let r = 310.0;
        let body = Rect::from_center_size(center, vec2(2.0 * r, 2.0 * r));
        painter.add(
            Shadow { offset: [0, 0], blur: 160, spread: 14, color: Color32::from_rgba_unmultiplied(91, 77, 180, glow) }
                .as_shape(body, CornerRadius::same(255)),
        );
        const RINGS: usize = 24;
        const SEG: usize = 72;
        let light = center + vec2(-0.36, 2.0 * hy - 1.0) * r;
        let far = 2.0 * r * (0.68f32).hypot(hy.max(1.0 - hy));
        let stops = [(0.0, [63.0, 95.0, 159.0]), (0.38, [28.0, 41.0, 80.0]), (0.72, [11.0, 13.0, 26.0]), (9.0, [11.0, 13.0, 26.0])];
        let color = |p: Pos2| {
            let t = (p - light).length() / far;
            let i = stops.iter().position(|s| s.0 > t).unwrap_or(3).max(1);
            let ((t0, a), (t1, b)) = (stops[i - 1], stops[i]);
            let k = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
            let c = |j: usize| (a[j] + (b[j] - a[j]) * k) as u8;
            Color32::from_rgb(c(0), c(1), c(2)).gamma_multiply(opacity)
        };
        // a malha só muda quando o centro muda (janela redimensionada): o resto do tempo é reaproveitada
        let key = egui::Id::NULL.with(("planet-mesh", ring));
        let cached = painter.ctx().data(|d| d.get_temp::<(Pos2, Arc<Mesh>)>(key));
        let mesh = match cached {
            Some((c, m)) if c == center => m,
            _ => {
            let mut m = Mesh::default();
            for ring_i in 0..=RINGS {
                for s in 0..SEG {
                    let a = s as f32 / SEG as f32 * 2.0 * PI;
                    let p = center + vec2(a.cos(), a.sin()) * (r * ring_i as f32 / RINGS as f32);
                    m.vertices.push(Vertex { pos: p, uv: WHITE_UV, color: color(p) });
                }
            }
            for ring_i in 0..RINGS {
                for s in 0..SEG {
                    let t = (s + 1) % SEG;
                    let (a0, a1) = ((ring_i * SEG + s) as u32, (ring_i * SEG + t) as u32);
                    let (b0, b1) = (a0 + SEG as u32, a1 + SEG as u32);
                    m.indices.extend([a0, a1, b0, a1, b1, b0]);
                }
            }
                let m = Arc::new(m);
                painter.ctx().data_mut(|d| d.insert_temp(key, (center, m.clone())));
                m
            }
        };
        painter.add(Shape::mesh(mesh));
        if ring {
            let c = center + vec2(-10.0, 25.0);
            let (sin, cos) = (-16f32).to_radians().sin_cos();
            let pts = (0..128)
                .map(|i| {
                    let a = i as f32 / 128.0 * 2.0 * PI;
                    let (x, y) = (440.0 * a.cos(), 95.0 * a.sin());
                    c + vec2(x * cos - y * sin, x * sin + y * cos)
                })
                .collect();
            painter.add(Shape::closed_line(pts, Stroke::new(2.0, Color32::from_white_alpha(33))));
        }
    }

    /// Duração de uma animação, respeitando "reduzir movimento".
    pub fn t(&self, secs: f32) -> f32 {
        if self.reduce_motion { 0.0 } else { secs * self.slow }
    }

    fn uv(&self, p: Pos2) -> Pos2 {
        pos2(
            ((p.x - self.win.min.x) / self.win.width().max(1.0)).clamp(0.0, 1.0),
            ((p.y - self.win.min.y) / self.win.height().max(1.0)).clamp(0.0, 1.0),
        )
    }

    /// Cor do fundo borrado naquele ponto (para a borda refletir o entorno).
    fn sample(&self, p: Pos2) -> [f32; 3] {
        let uv = self.uv(p);
        let x = ((uv.x * (W - 1) as f32) as usize).min(W - 1);
        let y = ((uv.y * (H - 1) as f32) as usize).min(H - 1);
        self.blur_px[y * W + x]
    }
}

// ---------- fundo gerado ----------

fn make_images() -> (egui::ColorImage, egui::ColorImage, Vec<[f32; 3]>) {
    let mut px = vec![[16.0 / 255.0, 17.0 / 255.0, 20.0 / 255.0]; W * H];
    // Poeira de estrelas: pontos discretos que dão ao vidro algo para dobrar (a refração só
    // aparece se houver detalhe atrás). Gerador determinístico: o fundo é sempre o mesmo.
    let mut seed: u32 = 0x9E37_79B9;
    let mut rnd = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / 16_777_216.0
    };
    let stars: Vec<(usize, usize, f32)> = (0..260)
        .map(|_| {
            let (x, y) = ((rnd() * W as f32) as usize, (rnd() * H as f32) as usize);
            (x.min(W - 1), y.min(H - 1), 0.18 + 0.38 * rnd())
        })
        .collect();
    for &(x, y, b) in &stars {
        let p = &mut px[y * W + x];
        p[0] += b;
        p[1] += b;
        p[2] += b * 1.1;
    }
    let sharp = to_image(&px);
    let mut bl = px;
    for _ in 0..3 {
        box_blur(&mut bl, 12);
    }
    // o vidro deixa a luz passar: a versão borrada fica mais viva que o fundo
    for c in &mut bl {
        for ch in c.iter_mut() {
            *ch = *ch * 1.35 + 0.02;
        }
    }
    // cores para a borda refletir o entorno: ANTES das estrelas, senão o matiz da borda "pisca"
    let colors = bl.clone();
    // na cópia borrada as estrelas viram pontos suaves (núcleo 3x3), como luzes fora de foco
    for &(x, y, b) in &stars {
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                let (xx, yy) = (x as i32 + dx, y as i32 + dy);
                if xx < 0 || yy < 0 || xx >= W as i32 || yy >= H as i32 {
                    continue;
                }
                let w = match (dx != 0, dy != 0) {
                    (false, false) => 0.60,
                    (true, true) => 0.15,
                    _ => 0.30,
                };
                let p = &mut bl[yy as usize * W + xx as usize];
                p[0] += b * w;
                p[1] += b * w;
                p[2] += b * w * 1.1;
            }
        }
    }
    (sharp, to_image(&bl), colors)
}

fn to_image(px: &[[f32; 3]]) -> egui::ColorImage {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
    let pixels = px.iter().map(|c| Color32::from_rgb(q(c[0]), q(c[1]), q(c[2]))).collect();
    egui::ColorImage::new([W, H], pixels)
}

fn blur_line(get: impl Fn(usize) -> [f32; 3], n: usize, r: usize, mut set: impl FnMut(usize, [f32; 3])) {
    let mut pre = vec![[0f32; 3]; n + 1];
    for i in 0..n {
        let v = get(i);
        for k in 0..3 {
            pre[i + 1][k] = pre[i][k] + v[k];
        }
    }
    for i in 0..n {
        let lo = i.saturating_sub(r);
        let hi = (i + r).min(n - 1);
        let cnt = (hi - lo + 1) as f32;
        let mut o = [0f32; 3];
        for k in 0..3 {
            o[k] = (pre[hi + 1][k] - pre[lo][k]) / cnt;
        }
        set(i, o);
    }
}

fn box_blur(px: &mut [[f32; 3]], r: usize) {
    let mut tmp = vec![[0f32; 3]; px.len()];
    for y in 0..H {
        blur_line(|i| px[y * W + i], W, r, |i, v| tmp[y * W + i] = v);
    }
    for x in 0..W {
        blur_line(|i| tmp[i * W + x], H, r, |i, v| px[i * W + x] = v);
    }
}

// ---------- geometria ----------

/// Contorno de um retângulo arredondado (sentido horário) com a normal de cada ponto.
/// Sempre devolve `4 * (seg + 1)` pontos, então contornos de tamanhos diferentes casam índice a índice.
fn rr_points(r: Rect, rad: f32, seg: usize) -> Vec<(Pos2, Vec2)> {
    let rad = rad.min(r.width() / 2.0).min(r.height() / 2.0).max(0.5);
    let corners = [
        (pos2(r.min.x + rad, r.min.y + rad), PI),
        (pos2(r.max.x - rad, r.min.y + rad), 1.5 * PI),
        (pos2(r.max.x - rad, r.max.y - rad), 0.0),
        (pos2(r.min.x + rad, r.max.y - rad), 0.5 * PI),
    ];
    let mut out = Vec::new();
    for (c, a0) in corners {
        for i in 0..=seg {
            let a = a0 + 0.5 * PI * i as f32 / seg as f32;
            let n = vec2(a.cos(), a.sin());
            out.push((c + n * rad, n));
        }
    }
    out
}

fn fan_mesh(
    pts: &[(Pos2, Vec2)],
    center: Pos2,
    tex: TextureId,
    uv: impl Fn(Pos2) -> Pos2,
    color: impl Fn(Pos2) -> Color32,
) -> Shape {
    let mut m = Mesh::with_texture(tex);
    m.vertices.push(Vertex { pos: center, uv: uv(center), color: color(center) });
    for (p, _) in pts {
        m.vertices.push(Vertex { pos: *p, uv: uv(*p), color: color(*p) });
    }
    let n = pts.len() as u32;
    for i in 0..n {
        m.indices.extend([0, 1 + i, 1 + (i + 1) % n]);
    }
    Shape::mesh(m)
}

fn flat(pts: &[(Pos2, Vec2)], center: Pos2, color: impl Fn(Pos2) -> Color32) -> Shape {
    fan_mesh(pts, center, TextureId::default(), |_| WHITE_UV, color)
}

/// Lente do vidro (refração). Perto da borda o vidro mostra o que está mais para dentro,
/// numa curva suave (forte na borda, some para o centro), e o corpo todo aumenta um pouco o
/// que está atrás, como uma lente convexa. É uma malha em anéis concêntricos: cada anel
/// lê a textura de um ponto deslocado, então o que passa por baixo se curva de verdade.
fn lens_mesh(bd: &Backdrop, rect: Rect, radius: f32) -> Shape {
    const RINGS: usize = 7;
    let depth = 14.0f32.min(rect.width().min(rect.height()) / 3.0);
    let amp = 18.0 * bd.distortion;
    let c = rect.center();
    let uvc = bd.uv(c);
    let mag = 1.0 - 0.02 * bd.distortion; // aumento do corpo todo (lente convexa)
    let sample = |q: Pos2| {
        let u = bd.uv(q);
        pos2(uvc.x + (u.x - uvc.x) * mag, uvc.y + (u.y - uvc.y) * mag)
    };
    let mut m = Mesh::with_texture(bd.blur.id());
    let mut n = 0;
    for i in 0..RINGS {
        let f = i as f32 / (RINGS - 1) as f32; // 0 = borda, 1 = dentro
        let s = depth * f;
        let disp = amp * (1.0 - f).powi(2);
        let ring = rr_points(rect.shrink(s), (radius - s).max(1.0), 10);
        n = ring.len();
        for (p, nv) in ring {
            m.vertices.push(Vertex { pos: p, uv: sample(p - nv * disp), color: Color32::WHITE });
        }
    }
    m.vertices.push(Vertex { pos: c, uv: sample(c), color: Color32::WHITE });
    let ci = (RINGS * n) as u32;
    for r in 0..RINGS - 1 {
        for i in 0..n {
            let j = (i + 1) % n;
            let (a0, a1) = ((r * n + i) as u32, (r * n + j) as u32);
            let (b0, b1) = (((r + 1) * n + i) as u32, ((r + 1) * n + j) as u32);
            m.indices.extend([a0, a1, b0, a1, b1, b0]);
        }
    }
    let last = ((RINGS - 1) * n) as u32;
    for i in 0..n as u32 {
        m.indices.extend([ci, last + i, last + (i + 1) % n as u32]);
    }
    Shape::mesh(m)
}

/// Borda iluminada: forte no canto superior esquerdo, reflexo fraco no oposto, e com o
/// matiz do fundo que está ao redor (o vidro reflete a cor do entorno).
/// É UM traço contínuo com cor por posição; segmentos soltos deixavam a borda tracejada.
fn rim(rect: Rect, radius: f32, width: f32, strength: f32, bd: Option<&Backdrop>) -> Vec<Shape> {
    let mut pts: Vec<Pos2> = rr_points(rect, radius, 12).into_iter().map(|(p, _)| p).collect();
    // Numa cápsula as duas curvas de uma ponta terminam no mesmo ponto. Um segmento de
    // comprimento zero no meio do traço faz o egui desenhar um espinho, então tiramos repetidos.
    pts.dedup_by(|a, b| (*a - *b).length() < 1e-3);
    if pts.len() > 1 && (pts[0] - pts[pts.len() - 1]).length() < 1e-3 {
        pts.pop();
    }
    let bd = bd.cloned();
    let rad = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.5);
    let c = rect.center();
    let half = rect.size() / 2.0 - vec2(rad, rad);
    let light = vec2(-0.6, -0.8).normalized();
    let stroke = PathStroke::new_uv(width, move |_, pos| {
        // normal da forma neste ponto (gradiente do retângulo arredondado)
        let d = pos - c;
        let q = vec2(d.x.clamp(-half.x, half.x), d.y.clamp(-half.y, half.y));
        let o = d - q;
        let n = if o.length() > 1e-3 { o.normalized() } else { vec2(0.0, -1.0) };
        let dot = n.dot(light);
        let front = dot.max(0.0).powf(1.6);
        let back = (-dot).max(0.0).powf(1.6) * 0.4;
        let a = ((0.10 + 0.85 * front + 0.35 * back) * strength).clamp(0.0, 1.0) * 255.0;
        let mut col = [1.0f32; 3];
        if let Some(bd) = &bd {
            let s = bd.sample(pos);
            let m = s[0].max(s[1]).max(s[2]).max(1e-3);
            for k in 0..3 {
                col[k] = 1.0 + (s[k] / m - 1.0) * 0.5;
            }
        }
        Color32::from_rgba_unmultiplied((col[0] * 255.0) as u8, (col[1] * 255.0) as u8, (col[2] * 255.0) as u8, a as u8)
    });
    vec![Shape::Path(PathShape::closed_line(pts, stroke))]
}

// ---------- Liquid Glass (camada funcional) ----------

/// Configuração de um efeito de vidro (equivale a `.regular.tint(..).interactive()`).
#[derive(Clone, Copy, Default)]
pub struct Glass {
    pub shadow: bool,
    /// Cor translúcida de destaque.
    pub tint: Option<Color32>,
    /// Brilho que segue o ponteiro: (posição, intensidade 0..1).
    pub glow: Option<(Pos2, f32)>,
    /// Variante *clear*: bem translúcida, sem desfoque nem escurecimento. Serve para uma lente
    /// pequena sobre o conteúdo (o botão do slider), que precisa deixar ver o trilho por baixo.
    pub clear: bool,
}

/// Todas as camadas do vidro (variante regular) para um retângulo.
pub fn glass_shapes(bd: &Backdrop, rect: Rect, radius: f32, g: Glass) -> Vec<Shape> {
    let mut out = Vec::new();
    if g.shadow {
        // a sombra acompanha o tamanho do elemento (um botão pequeno não projeta sombra de painel)
        let blur = (rect.height() * 0.6).clamp(8.0, 32.0);
        out.push(
            Shadow { offset: [0, (blur / 3.0) as i8], blur: blur as u8, spread: 0, color: Color32::from_black_alpha(75) }
                .as_shape(rect, CornerRadius::same(radius.min(255.0) as u8))
                .into(),
        );
    }
    let pts = rr_points(rect, radius, 10);
    let c = rect.center();

    // Acessibilidade: sem transparência, o vidro vira uma superfície opaca.
    if bd.reduce_transparency {
        let base = Color32::from_rgb(44, 46, 54);
        let fill = g.tint.map_or(base, |t| base.lerp_to_gamma(t.to_opaque(), 0.55));
        out.push(flat(&pts, c, |_| fill));
        out.extend(rim(rect, radius, 1.2, 0.7, None));
        return out;
    }

    if !g.clear {
        // 1. fundo borrado, com refração perto da borda
        out.push(lens_mesh(bd, rect, radius));
        // 2. escurece de leve: a variante regular ajusta a luminosidade para o texto ter contraste
        out.push(flat(&pts, c, |_| Color32::from_black_alpha(30)));
    }
    // 3. cor de destaque translúcida (tint): o fundo borrado continua visível por baixo
    if let Some(t) = g.tint {
        out.push(flat(&pts, c, |_| t.gamma_multiply(0.55)));
    }
    // 4. leve clareamento uniforme ("Brilho do vidro")
    let lift = (16.0 * bd.opacity).clamp(0.0, 255.0) as u8;
    out.push(flat(&pts, c, |_| Color32::from_white_alpha(lift)));
    // 5. reação ao ponteiro: um brilho suave que segue o mouse (só dentro da forma)
    if let Some((pos, strength)) = g.glow {
        let pos = pos2(
            pos.x.clamp(rect.min.x + 2.0, rect.max.x - 2.0),
            pos.y.clamp(rect.min.y + 2.0, rect.max.y - 2.0),
        );
        let reach = rect.width().min(rect.height()).max(40.0) * 1.6;
        let mut m = Mesh::default();
        let a_of = |p: Pos2| ((1.0 - (p - pos).length() / reach).clamp(0.0, 1.0) * 120.0 * strength) as u8;
        m.vertices.push(Vertex { pos, uv: WHITE_UV, color: Color32::from_white_alpha((120.0 * strength) as u8) });
        for (p, _) in &pts {
            m.vertices.push(Vertex { pos: *p, uv: WHITE_UV, color: Color32::from_white_alpha(a_of(*p)) });
        }
        let n = pts.len() as u32;
        for i in 0..n {
            m.indices.extend([0, 1 + i, 1 + (i + 1) % n]);
        }
        out.push(Shape::mesh(m));
    }
    // 6. uma única borda de luz
    out.extend(rim(rect, radius, 1.0, 0.65, Some(bd)));
    out
}

// ---------- material padrão (camada de conteúdo) ----------

/// Material padrão: desfoque leve e translúcido, sem brilho, sem borda iluminada, sem sombra.
/// É o que a documentação manda usar na camada de conteúdo.
pub fn material_shapes(bd: &Backdrop, rect: Rect, radius: f32) -> Vec<Shape> {
    let pts = rr_points(rect, radius, 10);
    let c = rect.center();
    let mut out = Vec::new();
    if bd.reduce_transparency {
        out.push(flat(&pts, c, |_| Color32::from_rgb(30, 32, 38)));
    } else {
        out.push(fan_mesh(&pts, c, bd.blur.id(), |p| bd.uv(p), |_| Color32::WHITE));
        out.push(flat(&pts, c, |_| Color32::from_black_alpha(60)));
    }
    let outline: Vec<Pos2> = pts.iter().map(|(p, _)| *p).collect();
    out.push(Shape::closed_line(outline, Stroke::new(1.0, Color32::from_white_alpha(22))));
    out
}

/// Cartão de conteúdo (material padrão). Desenha o fundo DEPOIS de saber o tamanho do conteúdo.
pub fn material_card<R>(
    ui: &mut egui::Ui,
    bd: &Backdrop,
    radius: f32,
    margin: i8,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let idx = ui.painter().add(Shape::Noop);
    let r = egui::Frame::NONE.inner_margin(egui::Margin::same(margin)).show(ui, add);
    ui.painter().set(idx, Shape::Vec(material_shapes(bd, r.response.rect, radius)));
    r.inner
}

// ---------- componentes de vidro ----------

/// Botão comum (sem vidro, para nunca empilhar vidro): cápsula preenchida; com `tint`, a ação principal.
pub fn button(
    ui: &mut egui::Ui,
    bd: &Backdrop,
    text: &str,
    size: Vec2,
    font_size: f32,
    tint: Option<Color32>,
    enabled: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    let ctx = ui.ctx().clone();
    let hov = ctx.animate_bool_with_time(resp.id.with("hov"), enabled && resp.hovered(), bd.t(0.15));
    let prs = ctx.animate_bool_with_time(resp.id.with("prs"), enabled && resp.is_pointer_button_down_on(), bd.t(0.08));
    let rect = rect.shrink2(vec2(2.5 * prs, 1.5 * prs));
    let fill = match tint {
        Some(t) => t.lerp_to_gamma(Color32::WHITE, 0.14 * hov).gamma_multiply(if enabled { 1.0 } else { 0.4 }),
        None => Color32::from_white_alpha(if enabled { 30 + (24.0 * hov) as u8 } else { 14 }),
    };
    ui.painter().add(Shape::Vec(pill(rect, rect.height() / 2.0, fill, 0.0)));
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(font_size),
        Color32::WHITE.gamma_multiply(if enabled { 1.0 } else { 0.55 }),
    );
    if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
}

/// Barra de progresso: trilho escuro e preenchimento na cor de destaque.
pub fn progress(ui: &mut egui::Ui, bd: &Backdrop, frac: f32, text: &str, accent: Color32) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), egui::Sense::hover());
    let f = ui.ctx().animate_value_with_time(resp.id, frac.clamp(0.0, 1.0), bd.t(0.25));
    let radius = rect.height() / 2.0;
    let p = ui.painter();
    let pts = rr_points(rect, radius, 10);
    p.add(flat(&pts, rect.center(), |_| Color32::from_black_alpha(140)));
    if f > 0.001 {
        let fill = rect.with_max_x(rect.left() + (rect.width() * f).max(rect.height()));
        p.add(flat(&rr_points(fill, radius, 10), fill.center(), |_| accent.gamma_multiply(0.75)));
    }
    p.add(outline(rect, radius, 36));
    p.text(rect.center(), egui::Align2::CENTER_CENTER, text, font("medium", 13.0), Color32::WHITE);
}

/// O bloco com estrela do ícone, com `h` de altura, centrado em `c`.
pub fn block(p: &egui::Painter, c: Pos2, h: f32) {
    // mesmas coordenadas do assets/icon.svg (o bloco vai de 92 a 428, centro em 256,260)
    let at = |x: f32, y: f32| c + vec2(x - 256.0, y - 260.0) * (h / 336.0);
    let face = |pts: &[(f32, f32)], col: Color32| {
        p.add(Shape::convex_polygon(pts.iter().map(|&(x, y)| at(x, y)).collect(), col, Stroke::NONE));
    };
    face(&[(256.0, 92.0), (404.0, 176.0), (256.0, 260.0), (108.0, 176.0)], Color32::from_rgb(143, 188, 255));
    face(&[(108.0, 176.0), (256.0, 260.0), (256.0, 428.0), (108.0, 344.0)], Color32::from_rgb(59, 130, 246));
    face(&[(404.0, 176.0), (256.0, 260.0), (256.0, 428.0), (404.0, 344.0)], Color32::from_rgb(36, 83, 184));
    // estrela: 4 curvas, preenchidas em leque a partir do centro
    let tips = [(256.0, 118.0), (352.0, 176.0), (256.0, 234.0), (160.0, 176.0), (256.0, 118.0)];
    let ctrls = [(270.0, 162.0), (270.0, 190.0), (242.0, 190.0), (242.0, 162.0)];
    let mut star = Mesh::default();
    star.colored_vertex(at(256.0, 176.0), Color32::WHITE);
    for (i, &(cx, cy)) in ctrls.iter().enumerate() {
        for k in 0..8 {
            let t = k as f32 / 8.0;
            let q = |a: f32, m: f32, b: f32| (1.0 - t) * (1.0 - t) * a + 2.0 * (1.0 - t) * t * m + t * t * b;
            star.colored_vertex(at(q(tips[i].0, cx, tips[i + 1].0), q(tips[i].1, cy, tips[i + 1].1)), Color32::WHITE);
        }
    }
    let n = star.vertices.len() as u32 - 1;
    for i in 0..n {
        star.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(star);
}

/// Desenho da engrenagem: aro com 8 dentes e um furo no meio.
pub fn gear(p: &egui::Painter, c: Pos2, col: Color32) {
    p.circle_stroke(c, 7.0, Stroke::new(2.6, col));
    p.circle_stroke(c, 2.6, Stroke::new(1.8, col));
    for k in 0..8 {
        let a = k as f32 * PI / 4.0;
        let dir = vec2(a.cos(), a.sin());
        p.line_segment([c + dir * 8.6, c + dir * 12.0], Stroke::new(3.6, col));
    }
}

// ---------- componentes do design (Início e Ajustes) ----------

/// Fonte da interface num dos pesos registrados em `setup_fonts`: "medium", "semibold" ou "extrabold".
pub fn font(weight: &str, size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(weight.into()))
}

/// Superfície escura translúcida. Com `lens`, o fundo borrado (e a refração) aparece por baixo; sem,
/// o que já está pintado atrás (o planeta) atravessa.
pub fn panel(bd: &Backdrop, rect: Rect, radius: f32, border: u8, lens: bool) -> Vec<Shape> {
    let mut out = vec![
        Shadow { offset: [0, 12], blur: 32, spread: 0, color: Color32::from_black_alpha(if border > 35 { 102 } else { 89 }) }
            .as_shape(rect, CornerRadius::same(radius as u8))
            .into(),
    ];
    let pts = rr_points(rect, radius, 10);
    let c = rect.center();
    if bd.reduce_transparency {
        out.push(flat(&pts, c, |_| Color32::from_rgb(29, 32, 41)));
    } else {
        if lens {
            out.push(lens_mesh(bd, rect, radius));
        }
        out.push(flat(&pts, c, |_| Color32::from_rgba_unmultiplied(32, 35, 46, 199)));
        // "Brilho do vidro": em 40% (o padrão) não acrescenta nada
        let lift = ((1.1 - bd.opacity).max(0.0) * 40.0) as u8;
        out.push(flat(&pts, c, |_| Color32::from_white_alpha(lift)));
    }
    out.push(outline(rect, radius, border));
    out
}

/// Brilho em volta dos botões na cor de destaque.
fn glow(rect: Rect, radius: f32, color: Color32) -> Shape {
    Shadow { offset: [0, 0], blur: 22, spread: 1, color: color.gamma_multiply(0.6) }
        .as_shape(rect, CornerRadius::same(radius.min(255.0) as u8))
        .into()
}

fn outline(rect: Rect, radius: f32, border: u8) -> Shape {
    Shape::Rect(egui::epaint::RectShape::stroke(
        rect,
        CornerRadius::same(radius.min(255.0) as u8),
        Stroke::new(1.0, Color32::from_white_alpha(border)),
        egui::StrokeKind::Inside,
    ))
}

/// Cápsula com preenchimento e borda de 1 px, como os botões do design.
pub fn btn(ui: &mut egui::Ui, bd: &Backdrop, text: &str, size: Vec2, font: egui::FontId, fill: Color32, border: u8) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    let hov = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered(), bd.t(0.15));
    let r = rect.height() / 2.0;
    let pts = rr_points(rect, r, 10);
    let p = ui.painter();
    // só o preenchimento opaco é o de destaque; os outros botões são translúcidos
    if fill.a() == 255 {
        p.add(glow(rect, r, fill));
    }
    p.add(flat(&pts, rect.center(), |_| fill));
    p.add(flat(&pts, rect.center(), |_| Color32::from_white_alpha((20.0 * hov) as u8)));
    p.add(outline(rect, r, border));
    p.text(rect.center(), egui::Align2::CENTER_CENTER, text, font, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub const CHROME: Color32 = Color32::from_rgba_unmultiplied_const(24, 26, 34, 166);

/// Botão redondo só com o ícone de baixar: aparece quando há atualização pronta.
pub fn update_button(ui: &mut egui::Ui, bd: &Backdrop, accent: Color32, label: &str) -> egui::Response {
    let resp = btn(ui, bd, "", vec2(40.0, 40.0), font("medium", 14.0), accent, 41);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let (p, c, s) = (ui.painter(), resp.rect.center(), Stroke::new(1.8, Color32::WHITE));
    p.line_segment([c + vec2(0.0, -8.0), c + vec2(0.0, 3.0)], s);
    p.line_segment([c + vec2(-5.0, -2.0), c + vec2(0.0, 3.0)], s);
    p.line_segment([c + vec2(5.0, -2.0), c + vec2(0.0, 3.0)], s);
    p.line_segment([c + vec2(-7.0, 8.0), c + vec2(7.0, 8.0)], s);
    resp.on_hover_text(label)
}

/// Botão redondo com a engrenagem de traço fino (Ajustes).
pub fn gear_button(ui: &mut egui::Ui, bd: &Backdrop, label: &str) -> egui::Response {
    let resp = btn(ui, bd, "", vec2(44.0, 44.0), font("medium", 14.0), CHROME, 41);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let (c, k) = (resp.rect.center(), 20.0 / 24.0);
    let (p, s) = (ui.painter(), Stroke::new(1.5, Color32::WHITE));
    p.circle_stroke(c, 3.2 * k, s);
    p.circle_stroke(c, 6.8 * k, s);
    for i in 0..8 {
        let a = i as f32 * PI / 4.0;
        let dir = vec2(a.cos(), a.sin());
        p.line_segment([c + dir * 6.8 * k, c + dir * 9.2 * k], s);
    }
    resp.on_hover_text(label)
}

/// Botão redondo com o ícone de terminal (console da JVM).
pub fn console_button(ui: &mut egui::Ui, bd: &Backdrop, label: &str) -> egui::Response {
    let resp = btn(ui, bd, "", vec2(44.0, 44.0), font("medium", 14.0), Color32::from_white_alpha(31), 41);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let (p, c, s) = (ui.painter(), resp.rect.center(), Stroke::new(1.5, Color32::WHITE));
    p.rect_stroke(Rect::from_center_size(c, vec2(18.0, 15.0)), 3, s, egui::StrokeKind::Middle);
    p.line(vec![c + vec2(-5.0, -3.0), c + vec2(-2.0, 0.0), c + vec2(-5.0, 3.0)], s);
    p.line_segment([c + vec2(0.5, 3.0), c + vec2(5.0, 3.0)], s);
    resp.on_hover_text(label)
}

/// O JOGAR: cápsula com luz em cima, sombra interna embaixo e letras espaçadas.
pub fn play_button(
    ui: &mut egui::Ui,
    bd: &Backdrop,
    text: &str,
    size: Vec2,
    font_size: f32,
    color: Color32,
    shine: bool,
    enabled: bool,
    progress: Option<(f32, &str)>,
) -> egui::Response {
    let (home, resp) = ui.allocate_exact_size(size, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    let ctx = ui.ctx().clone();
    let hov = ctx.animate_bool_with_time(resp.id.with("hov"), enabled && resp.hovered(), bd.t(0.15));
    let prs = ctx.animate_bool_with_time(resp.id.with("prs"), enabled && resp.is_pointer_button_down_on(), bd.t(0.08));
    // o botão vira uma barra de progresso (0 = botão, 1 = barra) e volta a ser botão no fim
    let morph = ctx.animate_bool_with_time(resp.id.with("morph"), progress.is_some(), bd.t(0.35));
    let frac = ctx.animate_value_with_time(resp.id.with("frac"), progress.map_or(0.0, |p| p.0).clamp(0.0, 1.0), bd.t(0.25));
    // o texto da barra continua visível enquanto ela volta a ser botão
    let text_id = resp.id.with("bar-text");
    if let Some((_, t)) = progress {
        ctx.data_mut(|d| d.insert_temp(text_id, t.to_string()));
    }
    let bar_text = ctx.data(|d| d.get_temp::<String>(text_id)).unwrap_or_default();
    // ímã: perto do ponteiro, o botão se desloca um pouco na direção dele (a área de clique fica fixa)
    let (mut want_x, mut want_y) = (0.0, 0.0);
    if enabled && morph == 0.0 && !bd.reduce_motion {
        if let Some(ptr) = ctx.pointer_hover_pos() {
            let off = (ptr - home.center()).abs() - home.size() / 2.0;
            let near = (1.0 - off.max(Vec2::ZERO).length() / MAGNET_REACH).clamp(0.0, 1.0);
            let pull = (ptr - home.center()) * (MAGNET_PULL * near);
            (want_x, want_y) = (pull.x.clamp(-MAGNET_MAX.x, MAGNET_MAX.x), pull.y.clamp(-MAGNET_MAX.y, MAGNET_MAX.y));
        }
    }
    let mx = ctx.animate_value_with_time(resp.id.with("mx"), want_x, bd.t(0.18));
    let my = ctx.animate_value_with_time(resp.id.with("my"), want_y, bd.t(0.18));
    let rect = Rect::from_center_size(home.center() + vec2(mx, my), size + (BAR_SIZE - size) * morph);
    let rect = rect.shrink2(vec2(2.5 * prs, 1.5 * prs));
    let mut p = ui.painter().clone();
    if !enabled {
        p.multiply_opacity(0.45 + 0.55 * morph);
    }
    let r = rect.height() / 2.0;
    let color = color.lerp_to_gamma(Color32::WHITE, 0.10 * hov);
    let layer = |shape: Rect, fill: Color32| flat(&rr_points(shape, r, 16), shape.center(), move |_| fill);
    p.add(Shadow { offset: [0, 8], blur: 26, spread: 0, color: Color32::from_black_alpha(102) }.as_shape(rect, CornerRadius::same(r as u8)));
    if shine && enabled {
        p.add(glow(rect, r, color));
    }
    if morph > 0.0 {
        // trilho da barra: a parte ainda não preenchida
        p.add(layer(rect, color.lerp_to_gamma(Color32::BLACK, 0.8).gamma_multiply(morph)));
    }
    // a parte colorida: o botão inteiro quando é botão, só a fração feita quando é barra
    let filled = 1.0 + (frac.max(0.04) - 1.0) * morph;
    let whole = p.clone(); // sem recorte (borda e texto)
    let p = p.with_clip_rect(rect.with_max_x(rect.left() + rect.width() * filled));
    p.add(layer(rect, color.lerp_to_gamma(Color32::BLACK, 0.25)));
    let inner = p.with_clip_rect(rect.with_max_y(rect.bottom() - 4.0 * (1.0 - morph)));
    inner.add(layer(rect.translate(vec2(0.0, -4.0 * (1.0 - morph))), color.lerp_to_gamma(Color32::WHITE, 0.22)));
    inner.add(layer(rect.translate(vec2(0.0, -4.0 * (1.0 - morph))).with_min_y(rect.top() + 2.0 * (1.0 - morph)), color));
    let p = whole;
    p.add(outline(rect, r, 77));
    let a = 1.0 - morph;
    if a > 0.02 {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font("extrabold", font_size), Color32::WHITE.gamma_multiply(a));
        job.sections[0].format.extra_letter_spacing = 1.5;
        let galley = p.layout_job(job);
        p.galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
    }
    if morph > 0.02 {
        p.text(rect.center(), egui::Align2::CENTER_CENTER, bar_text, font("medium", 12.5), Color32::WHITE.gamma_multiply(morph));
    }
    if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
}

/// Tamanho da barra em que o botão de jogar se transforma (cabe entre o seletor e o nick, mesmo na janela mínima).
const BAR_SIZE: Vec2 = vec2(280.0, 30.0);

/// Ímã do botão de jogar: alcance (px além da borda), força (fração da distância ao centro) e deslocamento máximo.
const MAGNET_REACH: f32 = 110.0;
const MAGNET_PULL: f32 = 0.12;
const MAGNET_MAX: Vec2 = vec2(14.0, 7.0);

/// Cápsula plana (sem desfoque) com borda iluminada: a seleção da barra lateral e o
/// destaque ao passar o ponteiro, que ficam DENTRO da folha de vidro (sem empilhar vidro).
pub fn pill(rect: Rect, radius: f32, fill: Color32, rim_strength: f32) -> Vec<Shape> {
    let pts = rr_points(rect, radius, 10);
    let mut v = vec![flat(&pts, rect.center(), |_| fill)];
    v.extend(rim(rect, radius, 1.0, rim_strength, None));
    v
}

// ---------- botão-lente (slider e interruptor) ----------

/// Botão de slider/interruptor: branco em repouso; ao tocar (`act` 0..1) cresce e vira uma
/// lente de vidro translúcida (variante clear) com brilho que segue o ponteiro.
fn knob(p: &egui::Painter, bd: &Backdrop, center: Pos2, base: Vec2, act: f32, hov: f32, glow: Option<Pos2>) {
    let size = base + vec2(10.0 * act + 2.0 * hov, 8.0 * act + 2.0 * hov);
    let rect = Rect::from_center_size(center, size);
    let r = size.y / 2.0;
    if act > 0.35 {
        let glow = glow.map(|g| (g, act));
        p.add(Shape::Vec(glass_shapes(bd, rect, r, Glass { shadow: true, clear: true, glow, ..Default::default() })));
    } else {
        p.add(Shape::from(
            Shadow { offset: [0, 2], blur: 6, spread: 0, color: Color32::from_black_alpha(110) }
                .as_shape(rect, CornerRadius::same(r as u8)),
        ));
        p.add(Shape::Vec(pill(rect, r, Color32::from_white_alpha((235.0 + 20.0 * hov) as u8), 0.0)));
    }
}

// ---------- slider de vidro ----------

/// Valor do slider para a posição `x` do ponteiro (função pura, com teste).
fn slider_value(x: f32, left: f32, right: f32, lo: f32, hi: f32, step: Option<f32>) -> f32 {
    let t = ((x - left) / (right - left).max(1.0)).clamp(0.0, 1.0);
    let mut v = lo + (hi - lo) * t;
    if let Some(s) = step.filter(|s| *s > 0.0) {
        v = lo + ((v - lo) / s).round() * s;
    }
    v.clamp(lo, hi)
}

/// Slider do design: trilho fino, parte percorrida e botão redondo na cor de destaque.
pub fn slider(ui: &mut egui::Ui, bd: &Backdrop, accent: Color32, value: &mut f32, lo: f32, hi: f32, step: Option<f32>) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), egui::Sense::click_and_drag());
    let (left, right) = (rect.left() + 8.0, rect.right() - 8.0);
    if resp.dragged() || resp.is_pointer_button_down_on() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let nv = slider_value(pos.x, left, right, lo, hi, step);
            if (nv - *value).abs() > f32::EPSILON {
                *value = nv;
                resp.mark_changed();
            }
        }
    }
    let t = if hi > lo { ((*value - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
    let c = pos2(left + (right - left) * t, rect.center().y);
    let p = ui.painter();
    let rail = Rect::from_center_size(rect.center(), vec2(rect.width(), 6.0));
    p.rect_filled(rail, 3, Color32::from_gray(59));
    p.rect_filled(rail.with_max_x(c.x), 3, accent);
    // balão com peso: o botão fica um pouco para trás do ponteiro e se inclina (e alonga) com a velocidade
    let lag = ui.ctx().animate_value_with_time(resp.id.with("lag"), c.x, bd.t(0.12));
    let tilt = ((c.x - lag) * 0.05).clamp(-0.6, 0.6);
    let r = if resp.hovered() || resp.dragged() { 9.0 } else { 8.0 };
    let ry = r + 6.0 * tilt.abs();
    let pts = (0..24).map(|i| {
        let a = i as f32 / 24.0 * std::f32::consts::TAU;
        let (x, y) = (r * a.cos(), ry * a.sin());
        c + vec2(x * tilt.cos() - y * tilt.sin(), x * tilt.sin() + y * tilt.cos())
    });
    p.add(Shape::convex_polygon(pts.collect(), accent, Stroke::NONE));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Posição do botão do interruptor (0 = desligado, 1 = ligado) para uma animação `t`.
fn toggle_x(track: Rect, knob_w: f32, t: f32) -> f32 {
    let (a, b) = (track.left() + 3.0 + knob_w / 2.0, track.right() - 3.0 - knob_w / 2.0);
    a + (b - a) * t.clamp(0.0, 1.0)
}

/// Interruptor no estilo Liquid Glass: trilho escuro que fica na cor de destaque quando ligado,
/// botão branco que, ao ser pressionado, vira lente de vidro. A linha toda é clicável.
pub fn toggle(ui: &mut egui::Ui, bd: &Backdrop, accent: Color32, value: &mut bool, text: &str) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), egui::Sense::click());
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    let track = Rect::from_min_size(pos2(rect.right() - 52.0, rect.center().y - 15.0), vec2(52.0, 30.0));
    switch(ui, bd, accent, &resp, track, *value);
    ui.painter().text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(15.0),
        Color32::WHITE,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// O trilho e a bolinha do interruptor (52×30), animados pelo estado de `resp`.
pub fn switch(ui: &egui::Ui, bd: &Backdrop, accent: Color32, resp: &egui::Response, track: Rect, value: bool) {
    let ctx = ui.ctx().clone();
    let down = resp.is_pointer_button_down_on();
    let on = ctx.animate_bool_with_time(resp.id.with("on"), value, bd.t(0.30));
    let hov = ctx.animate_bool_with_time(resp.id.with("hov"), resp.hovered(), bd.t(0.15));
    let act = ctx.animate_bool_with_time(resp.id.with("act"), down, bd.t(0.12));

    let p = ui.painter();
    let off = Color32::from_black_alpha(120);
    p.add(Shape::Vec(pill(track, 15.0, off.lerp_to_gamma(accent, on), 0.45)));
    // elástico: a bolinha estica no meio do caminho e volta redonda nas pontas
    let stretch = 16.0 * (std::f32::consts::PI * on).sin();
    knob(p, bd, pos2(toggle_x(track, 28.0, on), track.center().y), vec2(28.0 + stretch, 24.0), act, hov, resp.hover_pos());
}

/// Fundo das listas flutuantes (modpack, mods e conta).
pub fn menu_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(Color32::from_rgb(28, 30, 39))
        .stroke(Stroke::new(1.0, Color32::from_white_alpha(41)))
        .corner_radius(18)
        .inner_margin(egui::Margin::same(6))
}

/// Uma linha de texto cortada com reticências em `width`, centrada na altura de `at`.
pub fn line(p: &egui::Painter, at: Pos2, text: &str, font: egui::FontId, color: Color32, width: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let g = p.layout_job(job);
    p.galley(pos2(at.x, at.y - g.size().y / 2.0), g, color);
}

// ---------- animação de abertura ----------

/// Posição (0..1) do brilho da abertura para o tempo `t` em segundos; `None` quando já acabou.
pub fn reveal_progress(t: f32, dur: f32) -> Option<f32> {
    if dur <= 0.0 || t >= dur {
        return None;
    }
    let x = (t / dur).clamp(0.0, 1.0);
    Some(x * x * (3.0 - 2.0 * x)) // suaviza o começo e o fim
}

/// Véu do carregamento: a interface aparece apagada por baixo, ainda "sem vida".
const VEIL: Color32 = Color32::from_rgba_premultiplied(7, 9, 16, 224);

/// Faixa de brilho dourado inclinada, com a borda esquerda em `x0` (intensidade `k` 0..1).
fn shine(rect: Rect, x0: f32, band: f32, skew: f32, k: f32) -> Shape {
    let gold = |a: f32| Color32::from_rgba_unmultiplied(255, 196, 64, (a * k) as u8);
    let mut mesh = egui::Mesh::default();
    for (f, a) in [(0.0, 0.0), (0.5, 150.0), (1.0, 0.0)] {
        let x = x0 + band * f;
        mesh.colored_vertex(pos2(x + skew, rect.top()), gold(a));
        mesh.colored_vertex(pos2(x, rect.bottom()), gold(a));
    }
    for i in 0..4 {
        mesh.add_triangle(i, i + 1, i + 2);
    }
    Shape::mesh(mesh)
}

const BAND: f32 = 260.0;
const SKEW: f32 = 140.0;

/// Carregando: a interface fica sob o véu, que só "respira" de leve (`p` 0..1 é a fase).
/// O brilho dourado passa uma única vez, na revelação.
pub fn loading(rect: Rect, p: f32) -> Vec<Shape> {
    let breath = 1.0 - 0.07 * (p * std::f32::consts::PI).sin(); // começa e termina em 1, igual à revelação
    vec![Shape::rect_filled(rect, 0, VEIL.gamma_multiply(breath))]
}

/// Revelando: o brilho (`p` 0..1) varre a janela; à frente dele ainda é véu, atrás dele o
/// conteúdo já está aceso. Continua de `loading`, sem salto.
pub fn reveal(rect: Rect, p: f32) -> Vec<Shape> {
    let x0 = rect.left() - BAND - SKEW + (rect.width() + BAND + SKEW) * p;
    let mid = x0 + BAND / 2.0;
    let cover = Shape::convex_polygon(
        vec![pos2(mid + SKEW, rect.top()), pos2(rect.right() + SKEW, rect.top()), pos2(rect.right() + SKEW, rect.bottom()), pos2(mid, rect.bottom())],
        VEIL,
        Stroke::NONE,
    );
    vec![cover, shine(rect, x0, BAND, SKEW, 1.0)]
}

// ---------- barra de abas de vidro ----------

/// Posições das abas (função pura, com teste): cada aba tem a largura do texto mais a margem,
/// separadas por `gap`, começando em `x0`. Devolve (início, fim) de cada uma.
fn tab_spans(text_widths: &[f32], pad: f32, gap: f32, x0: f32) -> Vec<(f32, f32)> {
    let mut x = x0;
    text_widths
        .iter()
        .map(|w| {
            let span = (x, x + w + 2.0 * pad);
            x = span.1 + gap;
            span
        })
        .collect()
}

/// Barra de abas (controle segmentado) no estilo Liquid Glass: uma cápsula de vidro com a
/// seleção numa cápsula translúcida na cor de destaque que **desliza e se estica** de uma aba
/// para a outra (as duas pontas andam em velocidades diferentes). Devolve `changed()` ao trocar.
pub fn tabs(ui: &mut egui::Ui, bd: &Backdrop, accent: Color32, labels: &[&str], selected: &mut usize) -> egui::Response {
    let font = egui::FontId::proportional(15.0);
    let galleys: Vec<_> = labels
        .iter()
        .map(|l| ui.painter().layout_no_wrap(l.to_string(), font.clone(), Color32::WHITE))
        .collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x).collect();
    let (inset, h) = (4.0, 44.0);
    let spans = tab_spans(&widths, 16.0, 2.0, 0.0);
    let total = spans.last().map_or(0.0, |s| s.1) + 2.0 * inset;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(total, h), egui::Sense::hover());
    let ctx = ui.ctx().clone();
    let (y0, y1) = (rect.min.y + inset, rect.max.y - inset);
    let item = |i: usize| Rect::from_min_max(pos2(rect.min.x + inset + spans[i].0, y0), pos2(rect.min.x + inset + spans[i].1, y1));

    ui.painter().add(Shape::Vec(glass_shapes(bd, rect, h / 2.0, Glass { shadow: true, ..Default::default() })));

    // cliques e passagem do mouse em cada aba
    let mut hovs = Vec::new();
    for i in 0..labels.len() {
        let r = ui.interact(item(i), resp.id.with(("tab", i)), egui::Sense::click());
        hovs.push(ctx.animate_bool_with_time(resp.id.with(("hov", i)), r.hovered(), bd.t(0.15)));
        if r.clicked() && *selected != i {
            *selected = i;
            resp.mark_changed();
        }
        r.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    // seleção: a ponta da frente anda mais rápido que a de trás, então a cápsula se estica
    let sel = (*selected).min(labels.len() - 1);
    let target = item(sel);
    let left = ctx.animate_value_with_time(resp.id.with("selL"), target.min.x, bd.t(0.34));
    let right = ctx.animate_value_with_time(resp.id.with("selR"), target.max.x, bd.t(0.22));
    let cap = Rect::from_min_max(pos2(left.min(right - 20.0), y0), pos2(right.max(left + 20.0), y1));
    let radius = (y1 - y0) / 2.0;
    ui.painter().add(Shape::Vec(pill(cap, radius, accent.gamma_multiply(0.55), 1.0)));

    for i in 0..labels.len() {
        if i != sel && hovs[i] > 0.0 {
            ui.painter().add(Shape::Vec(pill(item(i), radius, Color32::from_white_alpha((24.0 * hovs[i]) as u8), 0.5 * hovs[i])));
        }
        let col = if i == sel { Color32::WHITE } else { Color32::from_white_alpha(215) };
        ui.painter().text(item(i).center(), egui::Align2::CENTER_CENTER, labels[i], font.clone(), col);
    }
    resp
}

/// Estado da direção da cápsula: `(último alvo, descendo?)`. A primeira chamada guarda o alvo sem
/// mudar o sentido; depois, um alvo diferente decide o sentido e o mesmo alvo o mantém.
fn next_dir(prev: Option<(f32, bool)>, top: f32) -> (f32, bool) {
    match prev {
        Some((p, down)) if top == p => (top, down),
        Some((p, _)) => (top, top > p),
        None => (top, true),
    }
}

/// Bordas (topo, base) animadas de uma cápsula que desliza na vertical: a borda da frente sai
/// primeiro e a de trás corre atrás. `id` identifica a cápsula; `origin` é o topo do contêiner.
pub fn slide_edges(ctx: &egui::Context, bd: &Backdrop, id: egui::Id, origin: f32, top: f32, bottom: f32) -> (f32, f32) {
    // tudo relativo à `origin` (topo do contêiner): se o contêiner se mexer (página subindo, janela
    // mudando de tamanho), a cápsula vai junto, sem reiniciar a animação nem trocar o sentido
    let (top, bottom) = (top - origin, bottom - origin);
    let dir_id = id.with("dir");
    let prev = ctx.data_mut(|d| d.get_temp::<(f32, bool)>(dir_id));
    let (_, down) = next_dir(prev, top);
    ctx.data_mut(|d| d.insert_temp(dir_id, (top, down)));
    let (lead, trail) = (bd.t(0.16), bd.t(0.38));
    let (t_top, t_bot) = if down { (trail, lead) } else { (lead, trail) };
    let top = ctx.animate_value_with_time(id.with("top"), top, t_top);
    let bot = ctx.animate_value_with_time(id.with("bot"), bottom, t_bot);
    // as bordas têm tempos diferentes: se a janela mudar de tamanho no meio, não deixa a base passar do topo
    (origin + top, origin + bot.max(top + 2.0))
}

/// Abas em coluna: uma folha de vidro com a seleção numa cápsula que desliza de um item para o outro.
pub fn side_tabs(ui: &mut egui::Ui, bd: &Backdrop, accent: Color32, width: f32, labels: &[&str], selected: &mut usize) {
    let (inset, h, gap) = (8.0, 46.0, 4.0);
    let n = labels.len() as f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 2.0 * inset + n * h + (n - 1.0) * gap), egui::Sense::hover());
    ui.painter().add(Shape::Vec(panel(bd, rect, 28.0, 41, true)));
    let item = |i: usize| Rect::from_min_size(rect.min + vec2(inset, inset + i as f32 * (h + gap)), vec2(width - 2.0 * inset, h));
    let ctx = ui.ctx().clone();
    let mut hovs = Vec::new();
    for (i, label) in labels.iter().enumerate() {
        let r = ui.interact(item(i), resp.id.with(("tab", i)), egui::Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, *label));
        hovs.push(ctx.animate_bool_with_time(resp.id.with(("hov", i)), r.hovered(), bd.t(0.15)));
        if r.clicked() {
            *selected = i;
        }
        r.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    let sel = (*selected).min(labels.len() - 1);
    // anima o deslocamento dentro da folha, para não "voar" quando a página entra subindo
    let target = item(sel);
    let (top, bot) = slide_edges(&ctx, bd, resp.id.with("sel"), rect.top(), target.top(), target.bottom());
    let cap = Rect::from_min_max(pos2(target.left(), top), pos2(target.right(), bot));
    ui.painter().add(glow(cap, 20.0, accent));
    ui.painter().add(Shape::Vec(pill(cap, 20.0, accent, 0.0)));
    for (i, label) in labels.iter().enumerate() {
        if i != sel && hovs[i] > 0.0 {
            ui.painter().add(Shape::Vec(pill(item(i), 20.0, Color32::from_white_alpha((24.0 * hovs[i]) as u8), 0.5 * hovs[i])));
        }
        ui.painter().text(item(i).left_center() + vec2(16.0, 0.0), egui::Align2::LEFT_CENTER, *label, font("medium", 14.0), Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::slider_value;

    #[test]
    fn slider_maps_position_to_value() {
        // 1..=16 em passos de 1, trilho de x=100 a x=400
        assert_eq!(slider_value(100.0, 100.0, 400.0, 1.0, 16.0, Some(1.0)), 1.0);
        assert_eq!(slider_value(400.0, 100.0, 400.0, 1.0, 16.0, Some(1.0)), 16.0);
        assert_eq!(slider_value(250.0, 100.0, 400.0, 1.0, 16.0, Some(1.0)), 9.0); // meio: 8,5 arredonda para 9
        // fora do trilho fica preso nas pontas
        assert_eq!(slider_value(-50.0, 100.0, 400.0, 1.0, 16.0, Some(1.0)), 1.0);
        assert_eq!(slider_value(900.0, 100.0, 400.0, 1.0, 16.0, Some(1.0)), 16.0);
        // contínuo, sem passo
        let v = slider_value(250.0, 100.0, 400.0, 0.0, 1.0, None);
        assert!((v - 0.5).abs() < 1e-6);
    }

    #[test]
    fn reveal_progress_runs_from_zero_to_one_then_ends() {
        use super::reveal_progress;
        assert_eq!(reveal_progress(0.0, 1.0), Some(0.0));
        assert!((reveal_progress(0.5, 1.0).unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(reveal_progress(1.0, 1.0), None);
        assert_eq!(reveal_progress(0.1, 0.0), None); // reduzir movimento: sem animação
    }

    #[test]
    fn slide_direction_follows_the_target_and_survives_repeated_frames() {
        use super::next_dir;
        let first = next_dir(None, 100.0);
        assert_eq!(first, (100.0, true));
        let up = next_dir(Some(first), 40.0); // foi para cima
        assert_eq!(up, (40.0, false));
        assert_eq!(next_dir(Some(up), 40.0), (40.0, false), "mesmo alvo: mantém o sentido");
        assert_eq!(next_dir(Some(up), 90.0), (90.0, true));
    }

    #[test]
    fn toggle_knob_travels_between_the_ends() {
        use super::{Rect, pos2, toggle_x, vec2};
        let track = Rect::from_min_size(pos2(10.0, 0.0), vec2(52.0, 30.0));
        let (off, on) = (toggle_x(track, 28.0, 0.0), toggle_x(track, 28.0, 1.0));
        assert!(off < on);
        assert!(off - 14.0 >= track.left(), "o botão desligado cabe no trilho");
        assert!(on + 14.0 <= track.right(), "o botão ligado cabe no trilho");
        assert_eq!(toggle_x(track, 28.0, 2.0), on); // fora de 0..1 fica preso
    }

    #[test]
    fn tab_spans_are_contiguous_and_ordered() {
        use super::tab_spans;
        let s = tab_spans(&[40.0, 80.0, 60.0], 16.0, 2.0, 0.0);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0], (0.0, 72.0)); // 40 + 2*16
        assert_eq!(s[1].0, 74.0); // gap de 2
        assert!(s.windows(2).all(|w| w[0].1 < w[1].0), "sem sobreposição");
        assert!(tab_spans(&[], 16.0, 2.0, 0.0).is_empty());
    }

    #[test]
    fn slider_tolerates_degenerate_track() {
        // trilho de largura zero não pode dar NaN
        let v = slider_value(10.0, 5.0, 5.0, 0.0, 1.0, None);
        assert!(v.is_finite());
    }
}

struct U { screen: vec4<f32>, accent: vec4<f32>, cell_fill: vec4<f32>, glow_new: vec4<f32> }
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var pages: texture_2d_array<f32>;
@group(0) @binding(2) var smp: sampler;
@group(0) @binding(3) var glyphs: texture_2d<f32>;
struct Glyph { uv:vec4<f32>, size:vec4<f32> }
struct Glyphs { entries:array<Glyph,9> }
@group(0) @binding(4) var<uniform> g:Glyphs;
struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) size: vec2<f32>,
    @location(2) @interpolate(flat) photo: vec4<f32>,
    @location(3) @interpolate(flat) uv: vec4<f32>,
    @location(4) @interpolate(flat) info: vec4<u32>,
    @location(5) @interpolate(flat) outline_opacity: f32,
    @location(6) @interpolate(flat) date_state: u32,
    @location(7) @interpolate(flat) kind: u32,
    @location(8) @interpolate(flat) clip: vec4<f32>,
    @location(9) @interpolate(flat) band: vec4<f32>,
    @location(10) @interpolate(flat) edge: vec4<f32>,
    @location(11) @interpolate(flat) glows: u32,
}
@vertex fn vs(@builtin(vertex_index) v: u32, @location(0) cell: vec4<f32>,
    @location(1) photo: vec4<f32>, @location(2) uv: vec4<f32>, @location(3) info: vec4<u32>, @location(4) outline_opacity: f32,
    @location(5) tier: u32, @location(6) date_state: u32,
    @location(7) kind: u32, @location(8) clip: vec4<f32>, @location(9) band: vec4<f32>, @location(10) edge: vec4<f32>,
    @location(11) glows: u32) -> Out {
    let corners = array<vec2<f32>,6>(vec2(0.,0.),vec2(1.,0.),vec2(0.,1.),vec2(0.,1.),vec2(1.,0.),vec2(1.,1.));
    var reach = 0.5;
    if kind == 3u { reach = edge.w; } // a halo: its glow reaches past the cell
    let local = corners[v] * (cell.zw + vec2(2. * reach)) - vec2(reach);
    let p = cell.xy + local;
    var o: Out;
    o.pos = vec4(p.x/u.screen.x*2.-1., 1.-p.y/u.screen.y*2., 0., 1.);
    o.local = local; o.size = cell.zw; o.photo = photo; o.uv = uv; o.info = info;
    o.outline_opacity = outline_opacity;
    o.date_state = date_state;
    o.kind = kind; o.clip = clip;
    o.band = band; o.edge = edge; o.glows = glows;
    return o;
}
fn box_distance(p: vec2<f32>, half: vec2<f32>, radius: f32) -> f32 {
    let q = abs(p) - half + vec2(radius);
    return length(max(q, vec2(0.))) + min(max(q.x,q.y),0.) - radius;
}
fn glyph(index:u32,local:vec2<f32>) -> vec4<f32> {
    let entry=g.entries[index]; let size=entry.size.xy*u.screen.z;
    if any(size<=vec2(0.)) { return vec4(0.); }
    if entry.size.z > 0. {
        if any(local<vec2(0.)) || any(local>=entry.size.zw) { return vec4(0.); }
        return textureLoad(glyphs,vec2<i32>(entry.uv.xy)+vec2<i32>(local),0);
    }
    if any(local<vec2(0.)) || any(local>=size) { return vec4(0.); }
    let half_texel=0.5/vec2<f32>(textureDimensions(glyphs));
    let uv=clamp(mix(entry.uv.xy,entry.uv.zw,local/size),entry.uv.xy+half_texel,entry.uv.zw-half_texel);
    let c=textureSampleLevel(glyphs,smp,uv,0.);
    return vec4(c.rgb*c.a,c.a);
}
fn badge(index:u32,p:vec2<f32>,width:f32,inset:f32) -> vec4<f32> {
    let left=width-floor((inset+g.entries[index].size.x)*u.screen.z+0.5);
    return glyph(index,p-vec2(left,floor(4.*u.screen.z+0.5)));
}
// Cards use the same cloud entry at 30 logical px. Rendered entries contain premultiplied
// device pixels; generated entries contain straight-alpha pixels and normalized UV bounds.
fn card_cloud(local:vec2<f32>) -> vec4<f32> {
    let entry=g.entries[8]; let size=vec2(30.*u.screen.z);
    if any(entry.size.xy<=vec2(0.)) || any(local<vec2(0.)) || any(local>=size) { return vec4(0.); }
    let dims=vec2<f32>(textureDimensions(glyphs)); let half_texel=0.5/dims;
    var bounds=entry.uv;
    if entry.size.z>0. { bounds=vec4(entry.uv.xy/dims,(entry.uv.xy+entry.size.zw)/dims); }
    let uv=clamp(mix(bounds.xy,bounds.zw,local/size),bounds.xy+half_texel,bounds.zw-half_texel);
    let c=textureSampleLevel(glyphs,smp,uv,0.);
    if entry.size.z>0. { return c; }
    return vec4(c.rgb*c.a,c.a);
}
// Use the same three-lobe low-pass kernel as the exact-fit CPU path. Its footprint is
// expressed in source texels per destination pixel. Crop the kernel and renormalize at
// an image boundary; no sample may come from an adjacent atlas cell.
fn lanczos(x: vec4<f32>) -> vec4<f32> {
    let p = x * 3.14159265;
    let w = 3.0 * sin(p) * sin(p / 3.0) / max(p*p, vec4(1e-12));
    return select(w, vec4(1.), abs(p) < vec4(0.0001));
}
fn minified(i: Out, t: vec2<f32>, dims: vec2<f32>, footprint: vec2<f32>) -> vec4<f32> {
    let low = i.uv.xy * dims;
    let high = i.uv.zw * dims;
    let center = mix(low, high, clamp(t, vec2(0.), vec2(1.)));
    let support = 3.0 * footprint;
    let first = vec2<i32>(ceil(max(low, center-support) - 0.5));
    let end = vec2<i32>(ceil(min(high, center+support) - 0.5));
    var sum = vec4(0.);
    var total = 0.;
    // Four horizontal coefficients per evaluation, reused across the vertical taps.
    for (var x=first.x; x<end.x; x+=4) {
        let xx = vec4<f32>(f32(x)) + vec4(0.5,1.5,2.5,3.5);
        let wx = select(vec4(0.), lanczos((xx-center.x)/footprint.x), xx<vec4(f32(end.x)));
        for (var y=first.y; y<end.y; y++) {
            let wy = lanczos(vec4((f32(y)+0.5-center.y)/footprint.y)).x;
            for (var j=0; j<min(4,end.x-x); j++) {
                let c = textureLoad(pages,vec2(x+j,y),i32(i.info.x),0);
                let weight = wx[j]*wy;
                sum += weight*vec4(c.rgb*c.a,c.a);
                total += weight;
            }
        }
    }
    return clamp(vec4(sum.rgb/max(sum.a,0.000001),sum.a/max(total,0.000001)),vec4(0.),vec4(1.));
}
@fragment fn fs(i: Out) -> @location(0) vec4<f32> {
    // Include the parent's half-pixel AA margin only at its outer edges. Internal partitions
    // are exact, nonoverlapping pixel boundaries, so tier draw order cannot erase another cover.
    if i.kind == 2u {
        let lo=select(i.clip.xy,vec2(-0.5),i.clip.xy==vec2(0.));
        let hi=select(i.clip.xy+i.clip.zw,i.size+vec2(0.5),i.clip.xy+i.clip.zw>=i.size);
        if any(i.local<lo) || any(i.local>=hi) { discard; }
    }
    let half = i.size * 0.5;
    var corner=4.;
    if i.kind==1u { corner=6.; } else if i.kind==2u { corner=8.; }
    let radius = min(corner * u.screen.z, min(half.x, half.y));
    let d = box_distance(i.local-half, half, radius);
    let cov = clamp(0.5-d, 0., 1.);
    if cov <= 0. { discard; }
    var col = vec4(u.cell_fill.rgb * u.cell_fill.a, u.cell_fill.a);
    if i.date_state != 2u && i.info.y != 0u && all(i.photo.zw > vec2(0.)) {
        let edge = clamp(min(i.local-i.photo.xy, i.photo.xy+i.photo.zw-i.local)+vec2(0.5),vec2(0.),vec2(1.));
        let t = (i.local-i.photo.xy)/i.photo.zw;
        let texel = 1. / vec2<f32>(textureDimensions(pages));
        let uv = clamp(mix(i.uv.xy,i.uv.zw,t),i.uv.xy+texel*0.5,i.uv.zw-texel*0.5);
        var pic = textureSampleLevel(pages,smp,uv,i32(i.info.x),0.);
        let footprint = (i.uv.zw-i.uv.xy) / (i.photo.zw * texel);
        // A complete photo thumbnail awaiting refinement uses the same sampler as final pixels.
        if i.info.y >= 2u && all(edge > vec2(0.)) && any(footprint > vec2(1.001)) {
            pic = minified(i, t, 1. / texel, max(footprint, vec2(1.)));
        }
        if i.info.y == 1u {
            // A small preview is softened, never dimmed or tinted. Clamp every tap to its own image.
            let off = texel * 0.75;
            pic = (pic * 4. + textureSampleLevel(pages,smp,clamp(uv+vec2(off.x,0.),i.uv.xy+texel*0.5,i.uv.zw-texel*0.5),i32(i.info.x),0.)
                + textureSampleLevel(pages,smp,clamp(uv-vec2(off.x,0.),i.uv.xy+texel*0.5,i.uv.zw-texel*0.5),i32(i.info.x),0.)
                + textureSampleLevel(pages,smp,clamp(uv+vec2(0.,off.y),i.uv.xy+texel*0.5,i.uv.zw-texel*0.5),i32(i.info.x),0.)
                + textureSampleLevel(pages,smp,clamp(uv-vec2(0.,off.y),i.uv.xy+texel*0.5,i.uv.zw-texel*0.5),i32(i.info.x),0.)) / 8.;
        }
        let a = pic.a * edge.x * edge.y;
        col = vec4(pic.rgb*a, a) + col*(1.-a);
    }
    if i.date_state == 1u && i.kind == 0u {
        let entry=g.entries[7];
        let pos=vec2(floor(4.*u.screen.z+0.5),i.size.y-floor((4.+entry.size.y)*u.screen.z+0.5));
        let b=glyph(7u,i.local-pos); col=b+col*(1.-b.a);
    } else if i.date_state == 2u {
        var b:vec4<f32>;
        if i.kind==0u {
            let pos=floor((i.size-g.entries[8].size.xy*u.screen.z)*0.5);
            b=glyph(8u,i.local-pos);
        } else {
            let pos=floor((i.size-vec2(30.*u.screen.z))*0.5);
            b=card_cloud(i.local-pos);
        }
        col=b+col*(1.-b.a);
    }
    // THE BAND (the Library's selection rim and rejected frame): its colour, already over the reference's ground,
    // replaces the cell in a ring `edge.x` logical px wide inside the rounded edge, by its fade `edge.y`.
    if i.kind == 0u && i.edge.x > 0. && i.edge.y > 0. {
        let ring_w = i.edge.x * u.screen.z;
        let inside = clamp(0.5-box_distance(i.local-half,half-vec2(ring_w),max(radius-ring_w,0.)),0.,1.);
        let k = (1.-inside) * i.edge.y;
        col = vec4(i.band.rgb*i.band.a, i.band.a)*k + col*(1.-k);
    }
    if i.info.w != 0u {
        let bw = 2. * u.screen.z;
        let inner = clamp(0.5-box_distance(i.local-half,half-vec2(bw),max(radius-bw,0.)),0.,1.);
        let a = clamp(1.-inner,0.,1.) * i.outline_opacity;
        col = u.accent*a + col*(1.-a);
    }
    // GridThumb's rest grammar: reject at the corner, flag left if both are present, then rating.
    var inset=4.;
    if i.kind==0u && (i.info.z & 16u)!=0u {
        let b=badge(1u,i.local,i.size.x,inset); col=b+col*(1.-b.a);
        inset+=g.entries[1].size.x+4.;
    }
    if i.kind==0u && (i.info.z & 8u)!=0u {
        let b=badge(0u,i.local,i.size.x,inset); col=b+col*(1.-b.a);
        inset+=g.entries[0].size.x+4.;
    }
    let rating=i.info.z & 7u;
    if i.kind==0u && rating>0u && rating<=5u {
        let b=badge(rating+1u,i.local,i.size.x,inset); col=b+col*(1.-b.a);
    }
    // A TILE'S PART-COVERED PIXELS AND THE GLOWS (the corner audit's finding 3 and review 61's B3, 22 November 2026):
    // they are laid over the glows that meet there, the part of the pixel the cell covers (`cov`) the tile's, the rest
    // (1 - cov) the glows', as drop shadows under a tile show at its smoothed edge: this tile's own glow and the glows
    // of the tiles round it (`clip`, `roll.rs` `with_glows`), added up as the halos' blend adds them in the gap (1 less
    // the product of what each leaves). Never REPLACE the glows there: the pixels a hair inside the half-pixel reach of
    // a straight edge, and every part-covered pixel of the curve, then read the bare ground (a dark line between the
    // band and its glow), and with this tile's glow alone the corners that face a glowing neighbour are darker than the
    // gap beside them. The cell's wholly covered pixels take no glow (`fs_halo`).
    if i.kind == 0u && cov < 1. {
        var lit = glow(i.local, i.size, i.edge.z);
        let left = left_by_neighbours(i.local, i.size, i.clip);
        if left < 1. { lit = 1. - (1. - lit) * left; }
        if lit > 0. {
            let g = lit * (1. - cov);
            let a = col.a * cov + g;
            var glow_rgb = vec3(g);
            if i.glows != 0u { glow_rgb = glow_colour(i.local, i.size, i.edge.z, i.clip, i.glows) * g; }
            return vec4((col.rgb * cov + glow_rgb) / max(a, 0.000001), a);
        }
    }
    // Slint imports this texture as straight alpha; coverage belongs only in alpha.
    return vec4(col.rgb / max(col.a, 0.000001), col.a * cov);
}
// GridThumb's drop shadow of a rounded box, as femtovg draws it (the shape filled, blurred with sigma = blur / 2, cut at
// three sigma): the separable erf form (Evan Wallace, "Fast rounded rectangle shadows"), four taps down.
fn erf2(x: vec2<f32>) -> vec2<f32> {
    let s = sign(x); let a = abs(x);
    var t = 1. + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    t = t * t;
    return s - s / (t * t);
}
fn shadow_x(x: f32, y: f32, sigma: f32, corner: f32, half_size: vec2<f32>) -> f32 {
    let delta = min(half_size.y - corner - abs(y), 0.);
    let curved = half_size.x - corner + sqrt(max(0., corner * corner - delta * delta));
    let integral = 0.5 + 0.5 * erf2((vec2(x) + vec2(-curved, curved)) * (sqrt(0.5) / sigma));
    return integral.y - integral.x;
}
fn rounded_shadow(p: vec2<f32>, half_size: vec2<f32>, sigma: f32, corner: f32) -> f32 {
    let low = p.y - half_size.y; let high = p.y + half_size.y;
    let start = clamp(-3. * sigma, low, high); let end = clamp(3. * sigma, low, high);
    let step = (end - start) / 4.;
    var y = start + step * 0.5; var value = 0.;
    for (var n = 0; n < 4; n++) {
        let g = exp(-(y * y) / (2. * sigma * sigma)) / (2.50662827 * sigma);
        value += shadow_x(p.x, p.y - y, sigma, corner, half_size) * g * step;
        y += step;
    }
    return value;
}
// The glow's alpha (white, `strength` at most) at `local` in a cell of `size`: GridThumb's drop shadow, 2 px down.
fn glow(local: vec2<f32>, size: vec2<f32>, strength: f32) -> f32 {
    if strength <= 0. { return 0.; }
    let half = size * 0.5;
    let radius = min(4. * u.screen.z, min(half.x, half.y));
    let sigma = 4.5 * u.screen.z;
    let p = local - half - vec2(0., 2. * u.screen.z);
    if any(abs(p) > half + vec2(3. * sigma)) { return 0.; }
    return clamp(rounded_shadow(p, half, sigma, radius), 0., 1.) * strength;
}
// What the glows of the eight tiles round a tile leave unlit at `local` (1: none of them glows): the product of
// 1 - glow for each, the sum the halos' blend makes. `clip` is `roll.rs` `with_glows`'s twelve bytes, three a float:
// the glows' alphas W, E, N | S, NW, NE | SW, SE, then the gaps in whole pixels west | east, north, south. The tiles
// are one size, so a neighbour's cell is this one moved by the size and the gap.
fn packed(v: u32, n: u32) -> f32 { return f32((v >> (8u * n)) & 255u); }
fn left_by_neighbours(local: vec2<f32>, size: vec2<f32>, clip: vec4<f32>) -> f32 {
    let a = u32(clip.x); let b = u32(clip.y); let c = u32(clip.z); let d = u32(clip.w);
    if (a | b | (c & 0xffffu)) == 0u { return 1.; }
    // This pixel's place in the west neighbour's cell is `local + west`, in the east neighbour's `local - east`.
    let west = vec2(size.x + packed(c, 2u), 0.); let east = vec2(size.x + packed(d, 0u), 0.);
    let north = vec2(0., size.y + packed(d, 1u)); let south = vec2(0., size.y + packed(d, 2u));
    var left = 1.;
    left *= 1. - glow(local + west, size, packed(a, 0u) / 255.);
    left *= 1. - glow(local - east, size, packed(a, 1u) / 255.);
    left *= 1. - glow(local + north, size, packed(a, 2u) / 255.);
    left *= 1. - glow(local - south, size, packed(b, 0u) / 255.);
    left *= 1. - glow(local + west + north, size, packed(b, 1u) / 255.);
    left *= 1. - glow(local - east + north, size, packed(b, 2u) / 255.);
    left *= 1. - glow(local + west - south, size, packed(c, 0u) / 255.);
    left *= 1. - glow(local - east - south, size, packed(c, 1u) / 255.);
    return left;
}
// THE COLOUR OF THE GLOWS THAT MEET AT `local` (a new photo's glow is blue, `u.glow_new`; every other glow white): each
// glow's colour weighted by its alpha there, this tile's (`strength`) and the eight round it (`clip`, as
// `left_by_neighbours` reads them; their colours are `glows`' bits 1 to 8, this tile's bit 0, `roll.rs` `with_glows`).
// Called only where a bit is set: with every glow white the shaders write white as they always did.
fn glow_colour(local: vec2<f32>, size: vec2<f32>, strength: f32, clip: vec4<f32>, glows: u32) -> vec3<f32> {
    let a = u32(clip.x); let b = u32(clip.y); let c = u32(clip.z); let d = u32(clip.w);
    let west = vec2(size.x + packed(c, 2u), 0.); let east = vec2(size.x + packed(d, 0u), 0.);
    let north = vec2(0., size.y + packed(d, 1u)); let south = vec2(0., size.y + packed(d, 2u));
    let at = array<vec2<f32>, 9>(local, local + west, local - east, local + north, local - south,
        local + west + north, local - east + north, local + west - south, local - east - south);
    let alpha = array<f32, 9>(strength, packed(a, 0u) / 255., packed(a, 1u) / 255., packed(a, 2u) / 255.,
        packed(b, 0u) / 255., packed(b, 1u) / 255., packed(b, 2u) / 255., packed(c, 0u) / 255., packed(c, 1u) / 255.);
    var sum = vec3(0.); var total = 0.;
    for (var n = 0u; n < 9u; n++) {
        let w = glow(at[n], size, alpha[n]);
        var colour = vec3(1.);
        if ((glows >> n) & 1u) != 0u { colour = u.glow_new.rgb; }
        sum += colour * w; total += w;
    }
    if total <= 0. { return vec3(1.); }
    return sum / total;
}
// A HALO instance (kind 3): the glow round its cell, white at `edge.z` (blue on a new photo, `glow_colour`), never inside the cell (the tile drawn after it
// covers its cell; on glass its fill is see-through, so the glow must not lie under it). It leaves out only the pixels
// the cell covers wholly: the tile replaces every pixel it touches and lays its part-covered pixels over the glows that
// meet there (`fs`), so a pixel at the edge is never left without the glow by a hair of float noise in either shader.
@fragment fn fs_halo(i: Out) -> @location(0) vec4<f32> {
    let half = i.size * 0.5;
    let radius = min(4. * u.screen.z, min(half.x, half.y));
    if box_distance(i.local-half, half, radius) <= -0.5 { discard; }
    let a = glow(i.local, i.size, i.edge.z);
    if a <= 0. { discard; }
    if i.glows == 0u { return vec4(1., 1., 1., a); }
    return vec4(glow_colour(i.local, i.size, i.edge.z, i.clip, i.glows), a);
}

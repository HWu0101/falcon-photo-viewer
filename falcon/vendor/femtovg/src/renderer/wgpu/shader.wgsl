struct Params {
    scissor_mat: mat3x4<f32>,
    paint_mat: mat3x4<f32>,
    inner_col: vec4<f32>,
    outer_col: vec4<f32>,
    scissor_ext: vec2<f32>,
    scissor_scale: vec2<f32>,
    extent: vec2<f32>,
    radius: f32,
    feather: f32,
    stroke_mult: f32,
    stroke_thr: f32,
    tex_type: f32,
    shader_type: f32,
    glyph_texture_type: f32, // 0 -> no glyph rendering, 1 -> alpha mask, 2 -> color texture
    image_blur_filter_sigma: f32,
    image_blur_filter_direction: vec2<f32>,
    image_blur_filter_coeff: vec3<f32>,
    // Falcon patch (A10, R2): SHADER_TYPE_RoundRect's corner radii (top left, top right, bottom right, bottom left).
    rrect_radii: vec4<f32>,
}

const SHADER_TYPE_FillGradient: i32 = 0;
const SHADER_TYPE_FillImage: i32 = 1;
const SHADER_TYPE_Stencil: i32 = 2;
const SHADER_TYPE_FillImageGradient: i32 = 3;
const SHADER_TYPE_FilterImage: i32 = 4;
const SHADER_TYPE_FillColor: i32 = 5;
const SHADER_TYPE_TextureCopyUnclipped: i32 = 6;
const SHADER_TYPE_FillColorUnclipped: i32 = 7;
const SHADER_TYPE_FillGradientConic: i32 = 8;
const SHADER_TYPE_FillImageGradientConic: i32 = 9;
const SHADER_TYPE_RoundRect: i32 = 10;

const TAU: f32 = 6.28318530717958647692528676655900577;

struct ViewSize {
    x: f32,
    y: f32,
    pad: vec2<f32>,
}

@group(0)
@binding(0)
var<uniform> viewSize: ViewSize;

@group(1)
@binding(0)
var<uniform> params: Params;

struct Vertex {
    vertex: vec2<f32>,
    tcoord: vec2<f32>,
}

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) ftcoord: vec2<f32>,
    @location(1) fpos: vec2<f32>,
};

@vertex
fn vs_main(
    @location(0) vertex: vec2<f32>,
    @location(1) tcoord: vec2<f32>,
) -> VertexOutput {
    var result: VertexOutput;
    result.ftcoord = tcoord;
    result.fpos = vertex;
    result.position = vec4<f32>(2.0 * vertex.x / viewSize.x - 1.0, 1.0 - 2.0 * vertex.y / viewSize.y, 0, 1);
    return result;
}

@vertex
fn vs_main_texture(
    @location(0) vertex: vec2<f32>,
    @location(1) tcoord: vec2<f32>,
) -> VertexOutput {
    var result: VertexOutput;
    result.ftcoord = tcoord;
    result.fpos = vertex;
    result.position = vec4<f32>(2.0 * vertex.x / viewSize.x - 1.0, 2.0 * vertex.y / viewSize.y - 1.0, 0, 1);
    return result;
}

@group(1)
@binding(1)
var image_texture: texture_2d<f32>;
@group(1)
@binding(2)
var image_sampler: sampler;

@group(1)
@binding(3)
var glyph_texture: texture_2d<f32>;
@group(1)
@binding(4)
var glyph_sampler: sampler;


@fragment
fn fs_main(vertex: VertexOutput) -> @location(0) vec4<f32> {
    var result: vec4<f32>;
    let shader_type_int: i32 = i32(params.shader_type);

    var strokeAlpha: f32 = 1.0;
    if (shader_type_int != SHADER_TYPE_TextureCopyUnclipped && shader_type_int != SHADER_TYPE_FillColorUnclipped && shader_type_int != SHADER_TYPE_FilterImage && shader_type_int != SHADER_TYPE_RoundRect) {
        strokeAlpha = strokeMask(vertex, params);
        if (strokeAlpha < params.stroke_thr) {
            discard;
        }
    }

    switch (shader_type_int) {
        case SHADER_TYPE_FillGradient: {
            // Gradient
            result = renderGradient(vertex, params);
        }
        case SHADER_TYPE_FillImageGradient: {
            // Image-based Gradient; sample a texture using the gradient position.
            result = renderImageGradient(vertex, params);
        }
        case SHADER_TYPE_FillImage: {
            // Image
            result = renderImage(vertex, params);
        }
        case SHADER_TYPE_FillColor: {
            // Plain color fill
            result = params.inner_col;
        }
        case SHADER_TYPE_TextureCopyUnclipped: {
            // Plain texture copy, unclipped
            return renderPlainTextureCopy(vertex, params);
        }
        case SHADER_TYPE_Stencil: {
            // Stencil fill
            result = vec4<f32>(1,1,1,1);
        }
        case SHADER_TYPE_FilterImage: {
            // Filter Image
            return renderFilteredImage(vertex, params);
        }
        case SHADER_TYPE_FillColorUnclipped: {
            // Plain color fill
            return params.inner_col;
        }
        case SHADER_TYPE_FillGradientConic: {
            let d = conicAngleFraction(vertex, params);
            return mix(params.inner_col,params.outer_col,d);
        }
        case SHADER_TYPE_FillImageGradientConic: {
            let d = conicAngleFraction(vertex, params);
            return textureSample(image_texture, image_sampler, vec2<f32>(d, 0.0));
        }
        case SHADER_TYPE_RoundRect: {
            // Falcon patch (A10, R2): the rounded rectangle's exact coverage. `paint_mat` maps the pixel's centre to the
            // rectangle's own space (its centre at the origin), `extent` is its half size, `feather` its border's width;
            // the border is the CSS one (inside the edge, the inner corners' radii less the border's width). The fill
            // shows inside the border; the border ring is the border over the fill (an opaque border hides it).
            let p: vec2<f32> = (params.paint_mat * vec3<f32>(vertex.fpos, 1.0)).xy;
            let bw: f32 = params.feather;
            let cov_out: f32 = rrCover(p, params.extent, params.rrect_radii);
            var cov_in: f32 = cov_out;
            if (bw > 0.0) {
                cov_in = rrCover(p, params.extent - vec2<f32>(bw, bw), max(params.rrect_radii - vec4<f32>(bw), vec4<f32>(0.0)));
            }
            let ring: f32 = max(cov_out - cov_in, 0.0);
            result = params.inner_col * cov_in + (params.outer_col + params.inner_col * (1.0 - params.outer_col.a)) * ring;
        }
        default: {
            result = vec4<f32>(0.0, 0.0, 1.0, 1.0);
        }
    }

    var scissor: f32 = scissorMask(vertex.fpos, params);

    if (params.glyph_texture_type != 0.0) {
        // Textured tris
        var mask: vec4<f32> = textureSample(glyph_texture, glyph_sampler, vertex.ftcoord);

        if (params.glyph_texture_type == 1) {
            mask = vec4<f32>(mask.x);
        } else {
            result = vec4<f32>(1, 1, 1, 1);
            mask = vec4<f32>(mask.xyz * mask.w, mask.w);
        }

        mask *= scissor;
        result *= mask;
    } else if (shader_type_int != SHADER_TYPE_Stencil && shader_type_int != SHADER_TYPE_FilterImage) {
        // Not stencil fill
        // Combine alpha
        result *= strokeAlpha * scissor;
    }

    return result;
}

fn conicAngleFraction(vertex: VertexOutput, params: Params) -> f32 {
    let pt: vec2<f32> = (params.paint_mat * vec3<f32>(vertex.fpos, 1.0)).xy;
    return (-atan2(pt.x,pt.y) / TAU) + 0.5;
}

// Falcon patch (A10, R2): the coverage of the pixel centred at `p` by the rounded rectangle of half size `ext` centred at
// the origin with corner radii `r4` (top left, top right, bottom right, bottom left; y down). The distance to the edge and
// the edge's normal there (the arc's own normal in a corner) give the exact share of a one-pixel square on the inner side
// of the edge's tangent line: exact for every straight edge at any angle, and within a few thousandths on an arc.
fn rrCorner(p: vec2<f32>, r4: vec4<f32>) -> f32 {
    if (p.x < 0.0) {
        if (p.y < 0.0) { return r4.x; }
        return r4.w;
    }
    if (p.y < 0.0) { return r4.y; }
    return r4.z;
}

fn halfPlaneCover(t: f32, n: vec2<f32>) -> f32 {
    // t: the pixel centre's distance INSIDE the edge (negative outside); n: the edge's unit normal, as absolute values.
    let a: f32 = max(n.x, n.y);
    let b: f32 = min(n.x, n.y);
    let u0: f32 = 0.5 * (a - b);
    let u1: f32 = 0.5 * (a + b);
    let at: f32 = abs(t);
    var c: f32 = 1.0;
    if (at <= u0) {
        c = 0.5 + at / a;
    } else if (at < u1) {
        let e: f32 = u1 - at;
        c = 1.0 - e * e / (2.0 * a * b);
    }
    return select(1.0 - c, c, t >= 0.0);
}

fn rrCover(p: vec2<f32>, ext: vec2<f32>, r4: vec4<f32>) -> f32 {
    if (ext.x <= 0.0 || ext.y <= 0.0) {
        return 0.0;
    }
    let r: f32 = clamp(rrCorner(p, r4), 0.0, min(ext.x, ext.y));
    if (r < 0.5) {
        // a square corner (or one rounded by less than half a pixel): the product of its two edges' coverages, exact for
        // a corner square to the pixels (an arc's tangent would round it by the pixel's own size)
        let o: vec2<f32> = abs(p) - ext;
        return clamp(0.5 - o.x, 0.0, 1.0) * clamp(0.5 - o.y, 0.0, 1.0);
    }
    let q: vec2<f32> = abs(p) - ext + vec2<f32>(r, r);
    var d: f32;
    var n: vec2<f32>;
    if (q.x > 0.0 && q.y > 0.0) {
        let l: f32 = length(q);
        d = l - r;
        n = q / max(l, 1e-6);
    } else {
        d = max(q.x, q.y) - r;
        n = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), q.x > q.y);
    }
    return halfPlaneCover(-d, n);
}

fn sdroundrect(pt: vec2<f32>, ext: vec2<f32>, rad: f32) -> f32 {
    let ext2: vec2<f32> = ext - vec2<f32>(rad,rad);
    let d: vec2<f32> = abs(pt) - ext2;
    return min(max(d.x,d.y),0.0) + length(max(d, vec2<f32>(0.0, 0.0))) - rad;
}

// Scissoring
fn scissorMask(p: vec2<f32>, params: Params) -> f32 {
    var sc: vec2<f32> = (abs((params.scissor_mat * vec3<f32>(p,1.0)).xy) - params.scissor_ext);
    sc = vec2(0.5,0.5) - sc * params.scissor_scale;
    return clamp(sc.x,0.0,1.0) * clamp(sc.y,0.0,1.0);
}

// Stroke - from [0..1] to clipped pyramid, where the slope is 1px.
fn strokeMask(vertex: VertexOutput, params: Params) -> f32 {
    return min(1.0, (1.0-abs(vertex.ftcoord.x*2.0-1.0))*params.stroke_mult) * min(1.0, vertex.ftcoord.y);
    // Using this smoothstep preduces maybe better results when combined with fringe_width of 2, but it may look blurrier
    // maybe this should be controlled via flag
    //return smoothstep(0.0, 1.0, (1.0-abs(vertex.ftcoord.x*2.0-1.0))*params.stroke_mult) * smoothstep(0.0, 1.0, vertex.ftcoord.y);
}

fn renderGradient(vertex: VertexOutput, params: Params) -> vec4<f32> {
    // Calculate gradient color using box gradient
    let pt: vec2<f32> = (params.paint_mat * vec3<f32>(vertex.fpos, 1.0)).xy;

    let d: f32 = clamp((sdroundrect(pt, params.extent, params.radius) + params.feather*0.5) / params.feather, 0.0, 1.0);
    return mix(params.inner_col,params.outer_col,d);
}

// Image-based Gradient; sample a texture using the gradient position.
fn renderImageGradient(vertex: VertexOutput, params: Params) -> vec4<f32> {
    // Calculate gradient color using box gradient
    let pt: vec2<f32> = (params.paint_mat * vec3<f32>(vertex.fpos, 1.0)).xy;

    let d: f32 = clamp((sdroundrect(pt, params.extent, params.radius) + params.feather*0.5) / params.feather, 0.0, 1.0);
    return textureSample(image_texture, image_sampler, vec2<f32>(d, 0.0));//mix(innerCol,outerCol,d);
}

fn renderImage(vertex: VertexOutput, params: Params) -> vec4<f32> {
    // Calculate color from texture
    let pt: vec2<f32> = (params.paint_mat * vec3<f32>(vertex.fpos, 1.0)).xy / params.extent;

    var color: vec4<f32> = textureSample(image_texture, image_sampler, pt);

    if (params.tex_type == 1) { color = vec4(color.xyz * color.w, color.w); }
    if (params.tex_type == 2) { color = vec4(color.x); }

    // Apply color tint and alpha.
    color *= params.inner_col;
    return color;
}

fn renderPlainTextureCopy(vertex: VertexOutput, params: Params) -> vec4<f32> {
    var color: vec4<f32> = textureSample(image_texture, image_sampler, vertex.ftcoord);

    if (params.tex_type == 1) { color = vec4(color.xyz * color.w, color.w); }
    if (params.tex_type == 2) { color = vec4(color.x); }
    // Apply color tint and alpha.
    color *= params.inner_col;
    return color;
}

fn renderFilteredImage(vertex: VertexOutput, params: Params) -> vec4<f32> {
    // Falcon (FALCON-CHANGES.md, "the blur filter's whole bell"; wgpu.rs hands the whole sigma): the taps go out to
    // 3 sigma, at most 96 a side. Upstream's count is ceil(1.5 sigma) with the sigma capped at 8, at most 12.
    let sampleCount: f32 = ceil(3.0 * params.image_blur_filter_sigma) + 1.0;
    let sampleLimit: f32 = 96.0;

    var gaussian_coeff: vec3<f32> = params.image_blur_filter_coeff;

    var color_sum: vec4<f32> = textureSample(image_texture, image_sampler, vertex.fpos.xy / params.extent) * gaussian_coeff.x;
    var coefficient_sum: f32 = gaussian_coeff.x;
    gaussian_coeff.x *= gaussian_coeff.y;
    gaussian_coeff.y *= gaussian_coeff.z;

    for (var i: f32 = 1.0; i <= sampleLimit; i += 1.) {
        // Work around GLES 2.0 limitation of only allowing constant loop indices
        // by breaking here (upstream's form, kept; the loop's limit is `sampleLimit`).
        if (i >= sampleCount) {
            break;
        }
        color_sum += textureSample(image_texture, image_sampler, (vertex.fpos.xy - i * params.image_blur_filter_direction) / params.extent) * gaussian_coeff.x;
        color_sum += textureSample(image_texture, image_sampler, (vertex.fpos.xy + i * params.image_blur_filter_direction) / params.extent) * gaussian_coeff.x;
        coefficient_sum += 2.0 * gaussian_coeff.x;

        // Compute the coefficients incrementally:
        // https://developer.nvidia.com/gpugems/gpugems3/part-vi-gpu-computing/chapter-40-incremental-computation-gaussian
        gaussian_coeff.x *= gaussian_coeff.y;
        gaussian_coeff.y *= gaussian_coeff.z;
    }

    var color: vec4<f32> = color_sum / coefficient_sum;

    if (params.tex_type == 1) { color = vec4<f32>(color.xyz * color.w, color.w); }
    if (params.tex_type == 2) { color = vec4<f32>(color.x); }

    return color;
}

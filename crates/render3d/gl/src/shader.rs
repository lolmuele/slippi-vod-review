//! The GLSL: HSD materials as HSDLib's viewer draws them (`HSDRawViewer/Shader/gx.frag`,
//! `gx_material.frag`, `gx_lightmap.frag`, `gx_alpha_test.frag`, `gx_uv.frag`; MIT), condensed
//! into one program. Per-pixel lighting (ambient, up to four infinite or point lights), the
//! ambient / diffuse / specular / extension texture passes with their colour and alpha
//! operations, each texture's own TEV stage, the PE alpha test, and GX fog.

pub const VERTEX: &str = r#"
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_nrm;
layout(location = 2) in vec4 a_clr;
layout(location = 3) in vec2 a_uv0;
layout(location = 4) in vec2 a_uv1;
uniform mat4 u_view_proj;
uniform float u_point_size;
// turns a mesh to the camera (identity for the others)
uniform mat4 u_model;
out vec3 v_pos;
out vec3 v_nrm;
out vec4 v_clr;
out vec2 v_uv0;
out vec2 v_uv1;
out float v_depth;
void main() {
    vec4 at = u_model * vec4(a_pos, 1.0);
    gl_Position = u_view_proj * at;
    gl_PointSize = u_point_size;
    v_pos = at.xyz;
    v_nrm = mat3(u_model) * a_nrm;
    v_clr = a_clr;
    v_uv0 = a_uv0;
    v_uv1 = a_uv1;
    v_depth = gl_Position.w;
}
"#;

pub const FRAGMENT: &str = r#"
in vec3 v_pos;
in vec3 v_nrm;
in vec4 v_clr;
in vec2 v_uv0;
in vec2 v_uv1;
in float v_depth;
out vec4 o_color;

uniform vec3 u_eye;
uniform mat3 u_view_rot;

// material
uniform vec4 u_amb_color;
uniform vec4 u_dif_color;
uniform vec4 u_spec_color;
uniform float u_alpha;
uniform float u_shininess;
// x: diffuse lighting, y: specular lighting, z: constant, w: vertex colour
uniform ivec4 u_mode;

// lights: w of the position 0 off, 1 infinite, 2 point; colour alpha: 1 diffuse + 2 specular
uniform vec3 u_ambient;
uniform vec4 u_light_pos[4];
uniform vec4 u_light_color[4];
uniform vec3 u_light_atten[4];

// fog: x type (0 none), y start, z end
uniform vec3 u_fog;
uniform vec4 u_fog_color;

// textures: x on, y coordinates (0 TEX0, 1 TEX1, 2 reflection), z passes (1 diffuse,
// 2 specular, 4 ambient, 8 extension), w colour op + 16 * alpha op
uniform ivec4 u_tex[4];
uniform float u_tex_blend[4];
uniform mat3 u_tex_mtx[4];
uniform sampler2D u_s0;
uniform sampler2D u_s1;
uniform sampler2D u_s2;
uniform sampler2D u_s3;

// TEV: x flags (1 colour, 2 alpha, 4 colour clamp, 8 alpha clamp), y ops (colour + 256 * alpha),
// z biases, w scales (likewise)
uniform ivec4 u_tev[4];
uniform ivec4 u_tev_cin[4];
uniform ivec4 u_tev_ain[4];
uniform vec4 u_tev_k[4];
uniform vec4 u_tev_0[4];
uniform vec4 u_tev_1[4];

// PE alpha test: x op (-1 none), y comp0, z comp1; refs; and the cut without a PE
uniform ivec3 u_alpha_test;
uniform vec2 u_alpha_ref;
uniform float u_alpha_cut;
// a flat colour over everything: rgb, amount (0 = none)
uniform vec4 u_tint;
// a light of the model's own (a fighter's colour animation): colour and strength, the
// direction it shines from (world), 0 off, 1 added over the colours by its strength, 2 one
// more diffuse light
uniform vec4 u_glow;
uniform vec3 u_glow_dir;
uniform int u_glow_mode;

vec4 sample_tex(int i, vec2 uv) {
    if (i == 1) return texture(u_s1, uv);
    if (i == 2) return texture(u_s2, uv);
    if (i == 3) return texture(u_s3, uv);
    return texture(u_s0, uv);
}

vec2 coords(int i, vec3 n) {
    vec2 c;
    if (u_tex[i].y == 2) {
        vec3 vn = u_view_rot * n;
        c = vn.xy * 0.5 + 0.5;
        c.y = 1.0 - c.y;
        return c;
    }
    c = u_tex[i].y == 1 ? v_uv1 : v_uv0;
    return (u_tex_mtx[i] * vec3(c, 1.0)).xy;
}

vec3 cin(int i, vec4 t, int s) {
    if (s == 8) return t.rgb;
    if (s == 9) return t.aaa;
    if (s == 12) return vec3(1.0);
    if (s == 13) return vec3(0.5);
    if (s == 15) return vec3(0.0);
    if (s == 128) return u_tev_k[i].rgb;
    if (s == 129) return u_tev_k[i].rrr;
    if (s == 130) return u_tev_k[i].ggg;
    if (s == 131) return u_tev_k[i].bbb;
    if (s == 132) return u_tev_k[i].aaa;
    if (s == 133) return u_tev_0[i].rgb;
    if (s == 134) return u_tev_0[i].aaa;
    if (s == 135) return u_tev_1[i].rgb;
    if (s == 136) return u_tev_1[i].aaa;
    return t.rgb;
}

float ain(int i, float t, int s) {
    if (s == 4) return t;
    if (s == 7) return 0.0;
    if (s == 64) return u_tev_k[i].r;
    if (s == 65) return u_tev_k[i].g;
    if (s == 66) return u_tev_k[i].b;
    if (s == 67) return u_tev_k[i].a;
    if (s == 68) return u_tev_0[i].a;
    if (s == 69) return u_tev_1[i].a;
    return 0.0;
}

float bias(int b) { return b == 1 ? 0.5 : (b == 2 ? -0.5 : 0.0); }
float scale(int s) { return s == 1 ? 2.0 : (s == 2 ? 4.0 : (s == 3 ? 0.5 : 1.0)); }

vec4 tex_fragment(int i, vec3 n) {
    vec4 t = sample_tex(i, coords(i, n));
    vec4 o = t;
    ivec4 tev = u_tev[i];
    if ((tev.x & 1) != 0) {
        vec3 a = cin(i, t, u_tev_cin[i].x);
        vec3 b = cin(i, t, u_tev_cin[i].y);
        vec3 c = cin(i, t, u_tev_cin[i].z);
        vec3 d = cin(i, t, u_tev_cin[i].w);
        int op = tev.y & 255;
        if (op <= 1) {
            vec3 m = a * (vec3(1.0) - c) + b * c;
            o.rgb = op == 0 ? d + m : d - m;
            o.rgb = (o.rgb + vec3(bias(tev.z & 255))) * scale(tev.w & 255);
            if ((tev.x & 4) != 0) o.rgb = clamp(o.rgb, 0.0, 1.0);
        } else {
            // comparisons: the red channel's (others are rare in stage files)
            o.rgb = d + (a.r > b.r ? c : vec3(0.0));
        }
    }
    if ((tev.x & 2) != 0) {
        float a = ain(i, t.a, u_tev_ain[i].x);
        float b = ain(i, t.a, u_tev_ain[i].y);
        float c = ain(i, t.a, u_tev_ain[i].z);
        float d = ain(i, t.a, u_tev_ain[i].w);
        int op = tev.y >> 8;
        float m = a * (1.0 - c) + b * c;
        o.a = op == 1 ? d - m : d + m;
        o.a = (o.a + bias(tev.z >> 8)) * scale(tev.w >> 8);
        if ((tev.x & 8) != 0) o.a = clamp(o.a, 0.0, 1.0);
    }
    return o;
}

vec4 tex_op(int i, vec4 c, vec4 p) {
    int cop = u_tex[i].w & 15;
    int aop = u_tex[i].w >> 4;
    float blend = u_tex_blend[i];
    if (cop == 1) { if (p.a != 0.0) c.rgb = mix(c.rgb, p.rgb, p.a); }
    else if (cop == 2) c.rgb = mix(c.rgb, p.rgb, p.a);
    else if (cop == 3) c.rgb = mix(c.rgb, p.rgb, blend);
    else if (cop == 4) c.rgb *= p.rgb;
    else if (cop == 5) c.rgb = p.rgb;
    else if (cop == 7) c.rgb += p.rgb * p.a;
    else if (cop == 8) c.rgb -= p.rgb * p.a;
    if (aop == 2) c.a = mix(c.a, p.a, blend);
    else if (aop == 3) c.a *= p.a;
    else if (aop == 4) c.a = p.a;
    else if (aop == 6) c.a += p.a;
    else if (aop == 7) c.a -= p.a;
    return c;
}

vec4 pass(vec4 c, int bit, vec4 tf[4]) {
    for (int i = 0; i < 4; i++) {
        if (u_tex[i].x == 1 && (u_tex[i].z & bit) != 0) c = tex_op(i, c, tf[i]);
    }
    return c;
}

bool cmp(int comp, float r, float a) {
    return comp == 7 || (comp == 1 && a < r) || (comp == 2 && a == r) || (comp == 3 && a <= r)
        || (comp == 4 && a > r) || (comp == 5 && a != r) || (comp == 6 && a >= r);
}

bool alpha_discard(float a) {
    if (u_alpha_test.x < 0) return a < u_alpha_cut;
    if (a <= 0.0) return true;
    bool r0 = cmp(u_alpha_test.y, u_alpha_ref.x, a);
    bool r1 = cmp(u_alpha_test.z, u_alpha_ref.y, a);
    int op = u_alpha_test.x;
    if (op == 0) return !(r0 && r1);
    if (op == 1) return !(r0 || r1);
    if (op == 2) return !(r0 != r1);
    return !(r0 == r1);
}

void main() {
    vec3 n = normalize(v_nrm);
    vec3 V = normalize(u_eye - v_pos);
    vec3 amb = vec3(0.0);
    vec3 dif = vec3(0.0);
    vec3 spec = vec3(0.0);
    bool lit_d = u_mode.x == 1;
    bool lit_s = u_mode.y == 1;
    if (u_mode.z == 1 && !lit_d) {
        dif = vec3(1.0);
    } else {
        if (!lit_d) dif = vec3(1.0);
        amb = u_ambient;
        for (int i = 0; i < 4; i++) {
            vec4 lp = u_light_pos[i];
            if (lp.w < 0.5) continue;
            vec3 L;
            float att = 1.0;
            if (lp.w < 1.5) {
                L = normalize(lp.xyz);
            } else {
                vec3 d = lp.xyz - v_pos;
                float dist = length(d);
                L = d / max(dist, 1e-4);
                vec3 k = u_light_atten[i];
                att = 1.0 / max(k.x + k.y * dist + k.z * dist * dist, 1e-4);
            }
            int fl = int(u_light_color[i].a + 0.5);
            vec3 lc = u_light_color[i].rgb * att;
            float nl = dot(n, L);
            if (lit_d && (fl & 1) != 0) dif += max(0.0, nl) * lc;
            if (lit_s && (fl & 2) != 0 && nl >= 0.0)
                spec += pow(max(0.0, dot(n, normalize(L + V))), max(u_shininess, 1.0)) * lc;
        }
    }
    float glow_lit = max(0.0, dot(n, normalize(u_glow_dir)));
    if (u_glow_mode == 2 && lit_d) dif += u_glow.rgb * glow_lit;
    // each texture once, for every pass that uses it
    vec4 tf[4];
    for (int i = 0; i < 4; i++) tf[i] = u_tex[i].x == 1 ? tex_fragment(i, n) : vec4(0.0);
    vec4 ap = pass(u_amb_color, 4, tf);
    // a vertex-coloured material takes its colour from the vertices instead (GX material source)
    vec3 dcol = u_mode.w == 1 ? vec3(1.0) : u_dif_color.rgb;
    vec4 dp = pass(vec4(dcol, u_alpha * u_dif_color.a), 1, tf);
    vec4 sp = pass(u_spec_color, 2, tf);
    vec4 c;
    // GX clamps a colour channel's lit colour (ambient + lights) to 1 before the textures
    c.rgb = dp.rgb * clamp(ap.rgb * amb + dif, 0.0, 1.0) + sp.rgb * spec;
    c.a = 1.0;
    c = pass(c, 8, tf);
    c.a = dp.a;
    if (u_mode.w == 1) c *= v_clr;
    // the colour animation's light over the colours (GX: a TEV stage adding it by the lit alpha)
    if (u_glow_mode == 1) c.rgb += u_glow.rgb * clamp(u_glow.a * glow_lit, 0.0, 1.0);
    if (u_fog.x > 0.5) {
        float z = clamp((v_depth - u_fog.y) / max(u_fog.z - u_fog.y, 1e-4), 0.0, 1.0);
        int k = int(u_fog.x + 0.5) & 7;
        float f = z;
        if (k == 4) f = 1.0 - exp2(-8.0 * z);
        else if (k == 5) f = 1.0 - exp2(-8.0 * z * z);
        else if (k == 6) f = exp2(-8.0 * (1.0 - z));
        else if (k == 7) f = exp2(-8.0 * (1.0 - z) * (1.0 - z));
        c.rgb = mix(c.rgb, u_fog_color.rgb, f);
    }
    if (alpha_discard(c.a)) discard;
    c.rgb = mix(c.rgb, u_tint.rgb, u_tint.a);
    o_color = vec4(clamp(c.rgb, 0.0, 1.0), clamp(c.a, 0.0, 1.0));
}
"#;

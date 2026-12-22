//! The GLSL: HSD materials as the game sets GX up for them (checked against the Melee
//! decompilation, `sysdolphin/baselib`: `HSD_LObjSetupInit`, `HSD_MObjSetup`, `MObjMakeTExp`,
//! `HSD_TObjSetup`, `HSD_SetupPEMode`). GX lights vertices, not pixels: a diffuse and a specular
//! colour per vertex, each clamped to 1; the fragment shader then does the TEV's work, clamping
//! after every stage: the material's colour, its ambient and diffuse textures, the diffuse
//! light, the specular colour with its textures and light, the extension textures, the
//! fighters' colour animations, and fog. Textures' own TEV stages as HSDLib's viewer computes
//! them (`HSDRawViewer/Shader/gx_*.frag`; MIT).

pub const VERTEX: &str = r#"
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_nrm;
layout(location = 2) in vec4 a_clr;
layout(location = 3) in vec2 a_uv0;
layout(location = 4) in vec2 a_uv1;
uniform mat4 u_view_proj;
uniform mat4 u_view;
uniform float u_point_size;
// turns a mesh to the camera (identity for the others)
uniform mat4 u_model;
uniform vec3 u_eye;
// where the mesh's joint is: its specular light is worked out once, from there
uniform vec3 u_origin;

// raster colour: 0 white, 1 the vertices', 2 lit
uniform int u_raster;
uniform bool u_specular;
uniform vec3 u_mat_ambient;
uniform float u_shininess;

uniform vec3 u_ambient;
uniform int u_lights;
// w: 1 infinitely far; colour w: 1 diffuse + 2 specular
uniform vec4 u_light_pos[8];
uniform vec4 u_light_color[8];
uniform vec3 u_light_dir[8];
uniform vec3 u_light_angle[8];
uniform vec3 u_light_dist[8];

uniform vec4 u_glow;
uniform vec3 u_glow_dir;

// x on, y coordinates (0 TEX0, 1 TEX1, 2 reflection, 3 highlight)
uniform ivec4 u_tex[4];
uniform mat3 u_tex_mtx[4];

out vec4 v_ras0;
out vec3 v_ras1;
out float v_glow;
out vec2 v_tc[4];
out float v_depth;
out vec3 v_pos;

vec3 unit(vec3 v) {
    float l = length(v);
    return l > 1e-6 ? v / l : vec3(0.0);
}

void main() {
    vec4 at = u_model * vec4(a_pos, 1.0);
    vec3 n = unit(mat3(u_model) * a_nrm);
    vec3 origin = (u_model * vec4(u_origin, 1.0)).xyz;
    gl_Position = u_view_proj * at;
    gl_PointSize = u_point_size;
    v_depth = gl_Position.w;
    v_pos = at.xyz;

    vec3 dif = u_mat_ambient * u_ambient;
    vec3 spec = vec3(0.0);
    vec3 cdir = unit(origin - u_eye);
    // the way to the first infinite light, for highlights
    vec3 far_light = vec3(0.0);
    for (int i = 0; i < u_lights; i++) {
        vec4 lp = u_light_pos[i];
        int kinds = int(u_light_color[i].w + 0.5);
        vec3 lc = u_light_color[i].rgb;
        bool infinite = lp.w > 0.5;
        if (infinite && far_light == vec3(0.0)) far_light = unit(lp.xyz);
        if ((kinds & 1) != 0) {
            vec3 to = infinite ? lp.xyz : lp.xyz - at.xyz;
            float d = length(to);
            vec3 l = unit(to);
            float att = 1.0;
            if (!infinite) {
                float c = max(0.0, dot(-l, u_light_dir[i]));
                vec3 a = u_light_angle[i];
                vec3 k = u_light_dist[i];
                att = max(0.0, a.x + a.y * c + a.z * c * c) / max(k.x + k.y * d + k.z * d * d, 1e-6);
            }
            dif += max(0.0, dot(n, l)) * att * lc;
        }
        if (u_specular && (kinds & 2) != 0) {
            vec3 lvec = infinite ? unit(-lp.xyz) : unit(origin - lp.xyz);
            vec3 l = -lvec;
            vec3 h = -unit(lvec + cdir);
            if (dot(n, l) >= 0.0) {
                float c = max(0.0, dot(n, h));
                float k = u_shininess * 0.5;
                float q = k + (1.0 - k) * c * c;
                spec += (q > 1e-6 ? c * c / q : 1.0) * lc;
            }
        }
    }
    v_ras0 = u_raster == 2 ? vec4(clamp(dif, 0.0, 1.0), 1.0) : (u_raster == 1 ? a_clr : vec4(1.0));
    v_ras1 = clamp(spec, 0.0, 1.0);
    v_glow = clamp(u_glow.a * max(0.0, dot(n, u_glow_dir)), 0.0, 1.0);

    vec3 vn = unit(mat3(u_view) * n);
    vec3 half_way = -0.5 * unit(mat3(u_view) * -far_light + vec3(0.0, 0.0, -1.0));
    for (int i = 0; i < 4; i++) {
        vec2 c = u_tex[i].y == 1 ? a_uv1 : a_uv0;
        if (u_tex[i].y == 2) {
            c = vec2(0.5 + 0.5 * vn.x, 0.5 - 0.5 * vn.y);
        } else if (u_tex[i].y == 3) {
            c = vec2(far_light == vec3(0.0) ? 1.0 : 0.5 - dot(half_way, vn));
        }
        v_tc[i] = (u_tex_mtx[i] * vec3(c, 1.0)).xy;
    }
}
"#;

pub const FRAGMENT: &str = r#"
in vec4 v_ras0;
in vec3 v_ras1;
in float v_glow;
in vec2 v_tc[4];
in float v_depth;
in vec3 v_pos;
out vec4 o_color;

// material
uniform vec4 u_dif_color;
uniform vec4 u_spec_color;
uniform bool u_vertex_color;
uniform bool u_lit;
uniform bool u_specular;

// fog: x type (0 none), y start, z end
uniform vec3 u_fog;
uniform vec4 u_fog_color;

// textures: x on, y coordinates, z passes (1 diffuse, 2 specular, 4 ambient, 8 extension),
// w colour op + 16 * alpha op
uniform ivec4 u_tex[4];
uniform float u_tex_blend[4];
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

// PE alpha test: x op, y comp0, z comp1; refs
uniform ivec3 u_alpha_test;
uniform vec2 u_alpha_ref;
// a flat colour over everything: rgb, amount (0 = none)
uniform vec4 u_tint;
// a colour animation's light over the colours, by its strength at the vertex
uniform vec4 u_glow;
// one colour instead of the material's (w 1)
uniform vec4 u_flat;
// pictures laid over it: how many, world space to each one's coordinates
uniform int u_projs;
// how much of the first is mixed in before it is laid over
uniform float u_mirror;
uniform mat4 u_proj[6];
uniform sampler2D u_p0;
uniform sampler2D u_p1;
uniform sampler2D u_p2;
uniform sampler2D u_p3;
uniform sampler2D u_p4;
uniform sampler2D u_p5;

vec3 laid_over(int i) {
    vec4 q = u_proj[i] * vec4(v_pos, 1.0);
    vec2 at = q.xy / (abs(q.w) > 1e-6 ? q.w : 1e-6);
    if (i == 0) return texture(u_p0, at).rgb;
    if (i == 1) return texture(u_p1, at).rgb;
    if (i == 2) return texture(u_p2, at).rgb;
    if (i == 3) return texture(u_p3, at).rgb;
    if (i == 4) return texture(u_p4, at).rgb;
    return texture(u_p5, at).rgb;
}

vec4 sample_tex(int i) {
    if (i == 1) return texture(u_s1, v_tc[1]);
    if (i == 2) return texture(u_s2, v_tc[2]);
    if (i == 3) return texture(u_s3, v_tc[3]);
    return texture(u_s0, v_tc[0]);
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

vec4 tex_fragment(int i) {
    vec4 t = sample_tex(i);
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

// `c` after texture `i`; its alpha only when it is used for the first time
vec4 tex_op(int i, vec4 c, vec4 p, bool first) {
    int cop = u_tex[i].w & 15;
    int aop = first ? u_tex[i].w >> 4 : 0;
    float blend = u_tex_blend[i];
    if (cop == 1) c.rgb = mix(c.rgb, p.rgb, p.a);
    else if (cop == 2) c.rgb = mix(c.rgb, p.rgb, p.rgb);
    else if (cop == 3) c.rgb = mix(c.rgb, p.rgb, blend);
    else if (cop == 4) c.rgb *= p.rgb;
    else if (cop == 5) c.rgb = p.rgb;
    else if (cop == 7) c.rgb += p.rgb;
    else if (cop == 8) c.rgb -= p.rgb;
    if (aop == 1) c.a = mix(c.a, p.a, p.a);
    else if (aop == 2) c.a = mix(c.a, p.a, blend);
    else if (aop == 3) c.a *= p.a;
    else if (aop == 4) c.a = p.a;
    else if (aop == 6) c.a += p.a;
    else if (aop == 7) c.a -= p.a;
    return clamp(c, 0.0, 1.0);
}

// the textures with a pass of `bits`, those with one of `done` for the second time
vec4 pass(vec4 c, int bits, int done, vec4 tf[4]) {
    for (int i = 0; i < 4; i++) {
        if (u_tex[i].x == 1 && (u_tex[i].z & bits) != 0)
            c = tex_op(i, c, tf[i], (u_tex[i].z & done) == 0);
    }
    return c;
}

bool cmp(int comp, float r, float a) {
    return comp == 7 || (comp == 1 && a < r) || (comp == 2 && a == r) || (comp == 3 && a <= r)
        || (comp == 4 && a > r) || (comp == 5 && a != r) || (comp == 6 && a >= r);
}

bool alpha_discard(float a) {
    bool r0 = cmp(u_alpha_test.y, u_alpha_ref.x, a);
    bool r1 = cmp(u_alpha_test.z, u_alpha_ref.y, a);
    int op = u_alpha_test.x;
    if (op == 0) return !(r0 && r1);
    if (op == 1) return !(r0 || r1);
    if (op == 2) return !(r0 != r1);
    return !(r0 == r1);
}

vec3 fogged(vec3 c) {
    if (u_fog.x < 0.5) return c;
    float z = clamp((v_depth - u_fog.y) / max(u_fog.z - u_fog.y, 1e-4), 0.0, 1.0);
    int k = int(u_fog.x + 0.5) & 7;
    float f = z;
    if (k == 4) f = 1.0 - exp2(-8.0 * z);
    else if (k == 5) f = 1.0 - exp2(-8.0 * z * z);
    else if (k == 6) f = exp2(-8.0 * (1.0 - z));
    else if (k == 7) f = exp2(-8.0 * (1.0 - z) * (1.0 - z));
    return mix(c, u_fog_color.rgb, f);
}

void main() {
    // each texture once, for every pass that uses it
    vec4 tf[4];
    for (int i = 0; i < 4; i++) tf[i] = u_tex[i].x == 1 ? tex_fragment(i) : vec4(0.0);
    vec4 c = u_vertex_color ? v_ras0 : u_dif_color;
    c = pass(c, 5, 0, tf);
    if (u_lit) c *= v_ras0;
    int done = 5;
    if (u_specular) {
        vec4 s = pass(vec4(u_spec_color.rgb, c.a), 2, done, tf);
        done = 7;
        c = vec4(clamp(c.rgb + s.rgb * v_ras1, 0.0, 1.0), s.a);
    }
    c = pass(c, 8, done, tf);
    if (u_mirror > 0.0) c.rgb = mix(c.rgb, laid_over(0), u_mirror);
    for (int i = 0; i < u_projs; i++) c.rgb *= laid_over(i);
    c.rgb = clamp(c.rgb + u_glow.rgb * v_glow, 0.0, 1.0);
    c.rgb = mix(c.rgb, u_tint.rgb, u_tint.a);
    if (u_flat.a > 0.5) c.rgb = u_flat.rgb;
    if (alpha_discard(c.a)) discard;
    o_color = vec4(fogged(c.rgb), c.a);
}
"#;

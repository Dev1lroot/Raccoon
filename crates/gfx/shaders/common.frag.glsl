// SPDX-License-Identifier: AGPL-3.0-or-later
// Shared fragment shader body. Must stay in sync with soft.rs.
IN_VARYING(0) vec2 v_local;
IN_VARYING(1) vec2 v_uv;
FLAT IN_VARYING(2) vec4 v_color;
FLAT IN_VARYING(3) vec4 v_color2;
FLAT IN_VARYING(4) vec4 v_radii;
FLAT IN_VARYING(5) vec4 v_params;
FLAT IN_VARYING(6) vec4 v_extra;
FLAT IN_VARYING(7) vec2 v_half;

// radii = (top-left, top-right, bottom-right, bottom-left), y grows downwards.
float sd_round_box(vec2 p, vec2 b, vec4 r) {
    float rr = (p.x > 0.0) ? ((p.y > 0.0) ? r.z : r.y) : ((p.y > 0.0) ? r.w : r.x);
    vec2 q = abs(p) - b + rr;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - rr;
}

void main() {
    int mode = int(v_params.x + 0.5);
    vec4 c;
    float d = sd_round_box(v_local, v_half, v_radii);
    float mask = clamp(0.5 - d, 0.0, 1.0);
    if (mode == 0) {
        float blur = v_params.y;
        if (blur > 0.0) {
            float ds = sd_round_box(v_local, v_half - 2.0 * blur, v_radii);
            mask = 1.0 - smoothstep(-blur, blur, ds);
        }
        if (v_extra.w > 0.5) {
            // Cut out the casting element's border box (outer shadows).
            float dh = sd_round_box(v_local - v_extra.xy, v_uv, v_radii);
            mask *= clamp(0.5 + dh, 0.0, 1.0);
        }
        c = vec4(v_color.rgb, v_color.a * mask);
    } else if (mode == 1) {
        float w = v_params.y;
        float di = sd_round_box(v_local, max(v_half - w, vec2(0.0)), max(v_radii - w, vec4(0.0)));
        c = vec4(v_color.rgb, v_color.a * mask * clamp(0.5 + di, 0.0, 1.0));
    } else if (mode == 2) {
        float a = TEXTURE(u_atlas, v_uv).a;
        c = vec4(v_color.rgb, v_color.a * a);
    } else if (mode == 3) {
        vec4 t = TEXTURE(u_atlas, v_uv);
        c = vec4(t.rgb, t.a * v_color.a * mask);
    } else {
        vec2 dir = v_extra.xy;
        float L = abs(v_half.x * dir.x) + abs(v_half.y * dir.y);
        float t = dot(v_local, dir) / max(2.0 * L, 0.0001) + 0.5;
        float t0 = v_params.z;
        float t1 = v_params.w;
        if ((t < t0 && t0 > -0.5) || (t >= t1 && t1 < 1.5)) discard;
        float lo = v_params.y;
        float hi = v_extra.w;
        float k = clamp((t - lo) / max(hi - lo, 0.0001), 0.0, 1.0);
        vec4 g = mix(v_color, v_color2, k);
        c = vec4(g.rgb, g.a * mask);
    }
    if (c.a <= 0.0) discard;
    FRAG_OUT = c;
}

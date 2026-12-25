// SPDX-License-Identifier: AGPL-3.0-or-later
// Shared fragment shader body. Must stay in sync with soft.rs.
IN_VARYING(0) vec4 v_local_uv;
IN_VARYING(1) vec2 v_pos;
FLAT IN_VARYING(2) vec4 v_color;
FLAT IN_VARYING(3) vec4 v_color2;
FLAT IN_VARYING(4) vec4 v_radii;
FLAT IN_VARYING(5) vec4 v_params;
FLAT IN_VARYING(6) vec4 v_extra;
FLAT IN_VARYING(7) vec4 v_half_ring;
FLAT IN_VARYING(8) vec4 v_clip;
FLAT IN_VARYING(9) vec4 v_clip_radii;
FLAT IN_VARYING(10) vec4 v_mask;
FLAT IN_VARYING(11) vec4 v_mask_uv;

// radii = (top-left, top-right, bottom-right, bottom-left), y grows
// downwards. A negative radius packs an ellipse: -(4 rx * 4096 + 4 ry).
// `shrink` is taken off every radius (inner edges of rings).
float sd_round_box(vec2 p, vec2 b, vec4 r, float shrink) {
    float rr = (p.x > 0.0) ? ((p.y > 0.0) ? r.z : r.y) : ((p.y > 0.0) ? r.w : r.x);
    if (rr < 0.0) {
        float k = floor(-rr / 4096.0);
        vec2 e = max(vec2(k, -rr - k * 4096.0) * 0.25 - shrink, vec2(0.0));
        vec2 q = abs(p) - b + e;
        if (q.x > 0.0 && q.y > 0.0 && e.x > 0.0 && e.y > 0.0) {
            // First-order distance to the ellipse.
            vec2 n = q / e;
            float f = length(n);
            return f * (f - 1.0) / max(length(n / e), 0.000001);
        }
        vec2 d = abs(p) - b;
        return max(d.x, d.y);
    }
    rr = max(rr - shrink, 0.0);
    vec2 q = abs(p) - b + rr;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - rr;
}

// Coverage of a rounded box (half size b) blurred with radius `blur`. The
// product of the axes is exact for square corners and thin boxes.
float blurred_box(vec2 p, vec2 b, vec4 radii, float blur) {
    vec2 a = smoothstep(vec2(-blur), vec2(blur), p + b) - smoothstep(vec2(-blur), vec2(blur), p - b);
    return min(1.0 - smoothstep(-blur, blur, sd_round_box(p, b, radii, 0.0)), a.x * a.y);
}

void main() {
    vec2 v_local = v_local_uv.xy;
    vec2 v_uv = v_local_uv.zw;
    vec2 v_half = v_half_ring.xy;
    int mode = int(v_params.x + 0.5);
    vec4 c;
    float d = sd_round_box(v_local, v_half, v_radii, 0.0);
    float mask = clamp(0.5 - d, 0.0, 1.0);
    if (mode == 0) {
        float blur = v_params.y;
        if (blur > 0.0) {
            mask = blurred_box(v_local, v_half - 2.0 * blur, v_radii, blur);
        }
        if (v_extra.w > 1.5) {
            // Inset shadow: the area outside the (blurred) hole.
            float dh = sd_round_box(v_local - v_extra.xy, v_uv, v_color2, 0.0);
            float b = v_extra.z;
            mask *= b > 0.0 ? smoothstep(-b, b, dh) : clamp(0.5 + dh, 0.0, 1.0);
        } else if (v_extra.w > 0.5) {
            // Cut out the casting element's border box (outer shadows).
            float dh = sd_round_box(v_local - v_extra.xy, v_uv, v_color2, 0.0);
            mask *= clamp(0.5 + dh, 0.0, 1.0);
        }
        c = vec4(v_color.rgb, v_color.a * mask);
    } else if (mode == 1) {
        float w = v_params.y;
        float di = sd_round_box(v_local, max(v_half - w, vec2(0.0)), v_radii, w);
        c = vec4(v_color.rgb, v_color.a * mask * clamp(0.5 + di, 0.0, 1.0));
    } else if (mode == 2) {
        float a = TEXTURE(u_atlas, v_uv).a;
        c = vec4(v_color.rgb, v_color.a * a);
    } else if (mode == 3) {
        // Videos and canvases have a texture of their own.
        vec4 t = v_params.y > 0.5 ? TEXTURE_LOD(u_media, v_uv, 0.0) : TEXTURE_LOD(u_atlas, v_uv, 0.0);
        c = vec4(t.rgb, t.a * v_color.a * mask);
    } else {
        float t;
        if (mode == 4) {
            // Linear: v_extra.xy is the direction.
            vec2 dir = v_extra.xy;
            float L = abs(v_half.x * dir.x) + abs(v_half.y * dir.y);
            t = dot(v_local, dir) / max(2.0 * L, 0.0001) + 0.5;
        } else if (mode == 5) {
            // Radial: centre and radii in v_uv (constant over the quad).
            t = length((v_local - v_uv.xy) / max(v_extra.xy, vec2(0.0001)));
        } else {
            // Conic: centre in v_uv, start angle in v_extra.x (turns).
            vec2 p = v_local - v_uv.xy;
            t = fract(atan(p.x, -p.y) / 6.28318530718 - v_extra.x);
        }
        float blur = v_extra.z;
        if (blur > 0.0) mask = blurred_box(v_local, v_half - 2.0 * blur, v_radii, blur);
        float t0 = v_params.z;
        float t1 = v_params.w;
        if ((t < t0 && t0 > -0.5) || (t >= t1 && t1 < 1.5)) discard;
        float lo = v_params.y;
        float hi = v_extra.w;
        float k = clamp((t - lo) / max(hi - lo, 0.0001), 0.0, 1.0);
        // Premultiplied interpolation (CSS Images 3).
        float a = mix(v_color.a, v_color2.a, k);
        vec3 rgb = mix(v_color.rgb * v_color.a, v_color2.rgb * v_color2.a, k) / max(a, 0.0001);
        c = vec4(rgb, a * mask);
    }
    if (v_clip.z > 0.0) {
        vec2 h = v_clip.zw * 0.5;
        vec2 p = v_pos - v_clip.xy - h;
        c.a *= clamp(0.5 - sd_round_box(p, h, v_clip_radii, 0.0), 0.0, 1.0);
        float ring = v_half_ring.z;
        if (ring > 0.0) c.a *= clamp(0.5 + sd_round_box(p, max(h - ring, vec2(0.0)), v_clip_radii, ring), 0.0, 1.0);
    }
    if (v_mask.z > 0.0) {
        vec2 m = (v_pos - v_mask.xy) / v_mask.zw;
        if (m.x < 0.0 || m.y < 0.0 || m.x > 1.0 || m.y > 1.0) discard;
        c.a *= TEXTURE(u_atlas, mix(v_mask_uv.xy, v_mask_uv.zw, m)).a;
    }
    if (c.a <= 0.0) discard;
    FRAG_OUT = c;
}

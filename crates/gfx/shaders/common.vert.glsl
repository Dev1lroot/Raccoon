// SPDX-License-Identifier: AGPL-3.0-or-later
// Shared quad vertex shader body. Expects VERTEX_ID, viewport uniform/push
// constant `u_viewport` and FLIP_Y defined by the per-API header.
layout(location = 0) in vec4 a_rect;
layout(location = 1) in vec4 a_uv;
layout(location = 2) in vec4 a_color;
layout(location = 3) in vec4 a_color2;
layout(location = 4) in vec4 a_radii;
layout(location = 5) in vec4 a_params;
layout(location = 6) in vec4 a_extra;

OUT_VARYING(0) vec2 v_local;
OUT_VARYING(1) vec2 v_uv;
FLAT OUT_VARYING(2) vec4 v_color;
FLAT OUT_VARYING(3) vec4 v_color2;
FLAT OUT_VARYING(4) vec4 v_radii;
FLAT OUT_VARYING(5) vec4 v_params;
FLAT OUT_VARYING(6) vec4 v_extra;
FLAT OUT_VARYING(7) vec2 v_half;

void main() {
    int vid = VERTEX_ID;
    vec2 corner = vec2(float(vid & 1), float((vid >> 1) & 1));
    vec2 pos = a_rect.xy + corner * a_rect.zw;
    pos.x += a_extra.z * (1.0 - corner.y) * a_rect.w;
    // Rotation (sin, cos - 1, pivot) in color2, except for gradients.
    if (int(a_params.x + 0.5) != 4 && (a_color2.x != 0.0 || a_color2.y != 0.0)) {
        float sn = a_color2.x;
        float cs = a_color2.y + 1.0;
        vec2 d = pos - a_color2.zw;
        pos = a_color2.zw + vec2(cs * d.x - sn * d.y, sn * d.x + cs * d.y);
    }
    v_half = a_rect.zw * 0.5;
    v_local = corner * a_rect.zw - v_half;
    v_uv = mix(a_uv.xy, a_uv.zw, corner);
    v_color = a_color;
    v_color2 = a_color2;
    v_radii = a_radii;
    v_params = a_params;
    v_extra = a_extra;
    vec2 ndc = pos / u_viewport * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, FLIP_Y * ndc.y, 0.0, 1.0);
}

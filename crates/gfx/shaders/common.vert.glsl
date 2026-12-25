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
// Affine transform minus the identity: (a - 1, b, c, d - 1); all zero = none.
layout(location = 7) in vec4 a_xf;
// Translation of the transform (x, y), clip ring width, clip space flag.
layout(location = 8) in vec4 a_xf2;
layout(location = 9) in vec4 a_clip;
layout(location = 10) in vec4 a_clip_radii;
layout(location = 11) in vec4 a_mask;
layout(location = 12) in vec4 a_mask_uv;

OUT_VARYING(0) vec4 v_local_uv;
OUT_VARYING(1) vec2 v_pos;
FLAT OUT_VARYING(2) vec4 v_color;
FLAT OUT_VARYING(3) vec4 v_color2;
FLAT OUT_VARYING(4) vec4 v_radii;
FLAT OUT_VARYING(5) vec4 v_params;
FLAT OUT_VARYING(6) vec4 v_extra;
FLAT OUT_VARYING(7) vec4 v_half_ring;
FLAT OUT_VARYING(8) vec4 v_clip;
FLAT OUT_VARYING(9) vec4 v_clip_radii;
FLAT OUT_VARYING(10) vec4 v_mask;
FLAT OUT_VARYING(11) vec4 v_mask_uv;

void main() {
    int vid = VERTEX_ID;
    vec2 corner = vec2(float(vid & 1), float((vid >> 1) & 1));
    vec2 pos = a_rect.xy + corner * a_rect.zw;
    // Synthetic italics.
    if (int(a_params.x + 0.5) == 2) pos.x += a_extra.z * (1.0 - corner.y) * a_rect.w;
    vec2 before = pos;
    pos += vec2(a_xf.x * pos.x + a_xf.z * pos.y, a_xf.y * pos.x + a_xf.w * pos.y) + a_xf2.xy;
    v_pos = a_xf2.w > 0.5 ? before : pos;
    vec2 h = a_rect.zw * 0.5;
    v_half_ring = vec4(h, a_xf2.z, 0.0);
    v_local_uv = vec4(corner * a_rect.zw - h, mix(a_uv.xy, a_uv.zw, corner));
    v_color = a_color;
    v_color2 = a_color2;
    v_radii = a_radii;
    v_params = a_params;
    v_extra = a_extra;
    v_clip = a_clip;
    v_clip_radii = a_clip_radii;
    v_mask = a_mask;
    v_mask_uv = a_mask_uv;
    vec2 ndc = pos / u_viewport * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, FLIP_Y * ndc.y, 0.0, 1.0);
}

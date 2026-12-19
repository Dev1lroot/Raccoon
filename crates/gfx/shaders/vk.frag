#version 450
#extension GL_GOOGLE_include_directive : require
// SPDX-License-Identifier: AGPL-3.0-or-later
layout(set = 0, binding = 0) uniform sampler2D u_atlas;
layout(location = 0) out vec4 o_color;
#define IN_VARYING(n) layout(location = n) in
#define FLAT flat
#define TEXTURE texture
#define FRAG_OUT o_color
#include "common.frag.glsl"

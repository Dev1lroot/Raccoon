#version 450
#extension GL_GOOGLE_include_directive : require
// SPDX-License-Identifier: AGPL-3.0-or-later
layout(push_constant) uniform Push { vec2 u_viewport; };
#define VERTEX_ID gl_VertexIndex
#define FLIP_Y 1.0
#define OUT_VARYING(n) layout(location = n) out
#define FLAT flat
#include "common.vert.glsl"

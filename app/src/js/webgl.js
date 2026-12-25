// SPDX-License-Identifier: AGPL-3.0-or-later
// WebGL 1 and 2. Evaluated the first time a page touches it, with the
// natives (H.gl*) and what it needs of the prelude (P). The rules that keep
// memory safe are native (raccoon_gfx::webgl); this file is the API's shape.
"use strict";
const { hidden, illegal, DOMException, Event, cvSource, setTimeout } = P;
const KEY = {};
const names = t => t.split(" ").map(p => { const [k, v] = p.split(":"); return [k, parseInt(v, 16)]; });
const C1 = names("DEPTH_BUFFER_BIT:100 STENCIL_BUFFER_BIT:400 COLOR_BUFFER_BIT:4000 POINTS:0 LINES:1 LINE_LOOP:2 LINE_STRIP:3 TRIANGLES:4 TRIANGLE_STRIP:5 TRIANGLE_FAN:6 ZERO:0 ONE:1 SRC_COLOR:300 ONE_MINUS_SRC_COLOR:301 SRC_ALPHA:302 ONE_MINUS_SRC_ALPHA:303 DST_ALPHA:304 ONE_MINUS_DST_ALPHA:305 DST_COLOR:306 ONE_MINUS_DST_COLOR:307 SRC_ALPHA_SATURATE:308 FUNC_ADD:8006 BLEND_EQUATION:8009 BLEND_EQUATION_RGB:8009 BLEND_EQUATION_ALPHA:883d FUNC_SUBTRACT:800a FUNC_REVERSE_SUBTRACT:800b BLEND_DST_RGB:80c8 BLEND_SRC_RGB:80c9 BLEND_DST_ALPHA:80ca BLEND_SRC_ALPHA:80cb CONSTANT_COLOR:8001 ONE_MINUS_CONSTANT_COLOR:8002 CONSTANT_ALPHA:8003 ONE_MINUS_CONSTANT_ALPHA:8004 BLEND_COLOR:8005 ARRAY_BUFFER:8892 ELEMENT_ARRAY_BUFFER:8893 ARRAY_BUFFER_BINDING:8894 ELEMENT_ARRAY_BUFFER_BINDING:8895 STREAM_DRAW:88e0 STATIC_DRAW:88e4 DYNAMIC_DRAW:88e8 BUFFER_SIZE:8764 BUFFER_USAGE:8765 CURRENT_VERTEX_ATTRIB:8626 FRONT:404 BACK:405 FRONT_AND_BACK:408 CULL_FACE:b44 BLEND:be2 DITHER:bd0 STENCIL_TEST:b90 DEPTH_TEST:b71 SCISSOR_TEST:c11 POLYGON_OFFSET_FILL:8037 SAMPLE_ALPHA_TO_COVERAGE:809e SAMPLE_COVERAGE:80a0 NO_ERROR:0 INVALID_ENUM:500 INVALID_VALUE:501 INVALID_OPERATION:502 OUT_OF_MEMORY:505 CW:900 CCW:901 LINE_WIDTH:b21 ALIASED_POINT_SIZE_RANGE:846d ALIASED_LINE_WIDTH_RANGE:846e CULL_FACE_MODE:b45 FRONT_FACE:b46 DEPTH_RANGE:b70 DEPTH_WRITEMASK:b72 DEPTH_CLEAR_VALUE:b73 DEPTH_FUNC:b74 STENCIL_CLEAR_VALUE:b91 STENCIL_FUNC:b92 STENCIL_FAIL:b94 STENCIL_PASS_DEPTH_FAIL:b95 STENCIL_PASS_DEPTH_PASS:b96 STENCIL_REF:b97 STENCIL_VALUE_MASK:b93 STENCIL_WRITEMASK:b98 STENCIL_BACK_FUNC:8800 STENCIL_BACK_FAIL:8801 STENCIL_BACK_PASS_DEPTH_FAIL:8802 STENCIL_BACK_PASS_DEPTH_PASS:8803 STENCIL_BACK_REF:8ca3 STENCIL_BACK_VALUE_MASK:8ca4 STENCIL_BACK_WRITEMASK:8ca5 VIEWPORT:ba2 SCISSOR_BOX:c10 COLOR_CLEAR_VALUE:c22 COLOR_WRITEMASK:c23 UNPACK_ALIGNMENT:cf5 PACK_ALIGNMENT:d05 MAX_TEXTURE_SIZE:d33 MAX_VIEWPORT_DIMS:d3a SUBPIXEL_BITS:d50 RED_BITS:d52 GREEN_BITS:d53 BLUE_BITS:d54 ALPHA_BITS:d55 DEPTH_BITS:d56 STENCIL_BITS:d57 POLYGON_OFFSET_UNITS:2a00 POLYGON_OFFSET_FACTOR:8038 TEXTURE_BINDING_2D:8069 SAMPLE_BUFFERS:80a8 SAMPLES:80a9 SAMPLE_COVERAGE_VALUE:80aa SAMPLE_COVERAGE_INVERT:80ab COMPRESSED_TEXTURE_FORMATS:86a3 DONT_CARE:1100 FASTEST:1101 NICEST:1102 GENERATE_MIPMAP_HINT:8192 BYTE:1400 UNSIGNED_BYTE:1401 SHORT:1402 UNSIGNED_SHORT:1403 INT:1404 UNSIGNED_INT:1405 FLOAT:1406 DEPTH_COMPONENT:1902 ALPHA:1906 RGB:1907 RGBA:1908 LUMINANCE:1909 LUMINANCE_ALPHA:190a UNSIGNED_SHORT_4_4_4_4:8033 UNSIGNED_SHORT_5_5_5_1:8034 UNSIGNED_SHORT_5_6_5:8363 FRAGMENT_SHADER:8b30 VERTEX_SHADER:8b31 MAX_VERTEX_ATTRIBS:8869 MAX_VERTEX_UNIFORM_VECTORS:8dfb MAX_VARYING_VECTORS:8dfc MAX_COMBINED_TEXTURE_IMAGE_UNITS:8b4d MAX_VERTEX_TEXTURE_IMAGE_UNITS:8b4c MAX_TEXTURE_IMAGE_UNITS:8872 MAX_FRAGMENT_UNIFORM_VECTORS:8dfd SHADER_TYPE:8b4f DELETE_STATUS:8b80 LINK_STATUS:8b82 VALIDATE_STATUS:8b83 ATTACHED_SHADERS:8b85 ACTIVE_UNIFORMS:8b86 ACTIVE_ATTRIBUTES:8b89 SHADING_LANGUAGE_VERSION:8b8c CURRENT_PROGRAM:8b8d NEVER:200 LESS:201 EQUAL:202 LEQUAL:203 GREATER:204 NOTEQUAL:205 GEQUAL:206 ALWAYS:207 KEEP:1e00 REPLACE:1e01 INCR:1e02 DECR:1e03 INVERT:150a INCR_WRAP:8507 DECR_WRAP:8508 VENDOR:1f00 RENDERER:1f01 VERSION:1f02 NEAREST:2600 LINEAR:2601 NEAREST_MIPMAP_NEAREST:2700 LINEAR_MIPMAP_NEAREST:2701 NEAREST_MIPMAP_LINEAR:2702 LINEAR_MIPMAP_LINEAR:2703 TEXTURE_MAG_FILTER:2800 TEXTURE_MIN_FILTER:2801 TEXTURE_WRAP_S:2802 TEXTURE_WRAP_T:2803 TEXTURE_2D:de1 TEXTURE:1702 TEXTURE_CUBE_MAP:8513 TEXTURE_BINDING_CUBE_MAP:8514 TEXTURE_CUBE_MAP_POSITIVE_X:8515 TEXTURE_CUBE_MAP_NEGATIVE_X:8516 TEXTURE_CUBE_MAP_POSITIVE_Y:8517 TEXTURE_CUBE_MAP_NEGATIVE_Y:8518 TEXTURE_CUBE_MAP_POSITIVE_Z:8519 TEXTURE_CUBE_MAP_NEGATIVE_Z:851a MAX_CUBE_MAP_TEXTURE_SIZE:851c TEXTURE0:84c0 TEXTURE1:84c1 TEXTURE2:84c2 TEXTURE3:84c3 TEXTURE4:84c4 TEXTURE5:84c5 TEXTURE6:84c6 TEXTURE7:84c7 TEXTURE8:84c8 TEXTURE9:84c9 TEXTURE10:84ca TEXTURE11:84cb TEXTURE12:84cc TEXTURE13:84cd TEXTURE14:84ce TEXTURE15:84cf TEXTURE16:84d0 TEXTURE17:84d1 TEXTURE18:84d2 TEXTURE19:84d3 TEXTURE20:84d4 TEXTURE21:84d5 TEXTURE22:84d6 TEXTURE23:84d7 TEXTURE24:84d8 TEXTURE25:84d9 TEXTURE26:84da TEXTURE27:84db TEXTURE28:84dc TEXTURE29:84dd TEXTURE30:84de TEXTURE31:84df ACTIVE_TEXTURE:84e0 REPEAT:2901 CLAMP_TO_EDGE:812f MIRRORED_REPEAT:8370 FLOAT_VEC2:8b50 FLOAT_VEC3:8b51 FLOAT_VEC4:8b52 INT_VEC2:8b53 INT_VEC3:8b54 INT_VEC4:8b55 BOOL:8b56 BOOL_VEC2:8b57 BOOL_VEC3:8b58 BOOL_VEC4:8b59 FLOAT_MAT2:8b5a FLOAT_MAT3:8b5b FLOAT_MAT4:8b5c SAMPLER_2D:8b5e SAMPLER_CUBE:8b60 VERTEX_ATTRIB_ARRAY_ENABLED:8622 VERTEX_ATTRIB_ARRAY_SIZE:8623 VERTEX_ATTRIB_ARRAY_STRIDE:8624 VERTEX_ATTRIB_ARRAY_TYPE:8625 VERTEX_ATTRIB_ARRAY_NORMALIZED:886a VERTEX_ATTRIB_ARRAY_POINTER:8645 VERTEX_ATTRIB_ARRAY_BUFFER_BINDING:889f IMPLEMENTATION_COLOR_READ_TYPE:8b9a IMPLEMENTATION_COLOR_READ_FORMAT:8b9b COMPILE_STATUS:8b81 LOW_FLOAT:8df0 MEDIUM_FLOAT:8df1 HIGH_FLOAT:8df2 LOW_INT:8df3 MEDIUM_INT:8df4 HIGH_INT:8df5 FRAMEBUFFER:8d40 RENDERBUFFER:8d41 RGBA4:8056 RGB5_A1:8057 RGB565:8d62 DEPTH_COMPONENT16:81a5 STENCIL_INDEX8:8d48 DEPTH_STENCIL:84f9 RENDERBUFFER_WIDTH:8d42 RENDERBUFFER_HEIGHT:8d43 RENDERBUFFER_INTERNAL_FORMAT:8d44 RENDERBUFFER_RED_SIZE:8d50 RENDERBUFFER_GREEN_SIZE:8d51 RENDERBUFFER_BLUE_SIZE:8d52 RENDERBUFFER_ALPHA_SIZE:8d53 RENDERBUFFER_DEPTH_SIZE:8d54 RENDERBUFFER_STENCIL_SIZE:8d55 FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE:8cd0 FRAMEBUFFER_ATTACHMENT_OBJECT_NAME:8cd1 FRAMEBUFFER_ATTACHMENT_TEXTURE_LEVEL:8cd2 FRAMEBUFFER_ATTACHMENT_TEXTURE_CUBE_MAP_FACE:8cd3 COLOR_ATTACHMENT0:8ce0 DEPTH_ATTACHMENT:8d00 STENCIL_ATTACHMENT:8d20 DEPTH_STENCIL_ATTACHMENT:821a NONE:0 FRAMEBUFFER_COMPLETE:8cd5 FRAMEBUFFER_INCOMPLETE_ATTACHMENT:8cd6 FRAMEBUFFER_INCOMPLETE_MISSING_ATTACHMENT:8cd7 FRAMEBUFFER_INCOMPLETE_DIMENSIONS:8cd9 FRAMEBUFFER_UNSUPPORTED:8cdd FRAMEBUFFER_BINDING:8ca6 RENDERBUFFER_BINDING:8ca7 MAX_RENDERBUFFER_SIZE:84e8 INVALID_FRAMEBUFFER_OPERATION:506 UNPACK_FLIP_Y_WEBGL:9240 UNPACK_PREMULTIPLY_ALPHA_WEBGL:9241 CONTEXT_LOST_WEBGL:9242 UNPACK_COLORSPACE_CONVERSION_WEBGL:9243 BROWSER_DEFAULT_WEBGL:9244");
const C2 = names("READ_BUFFER:c02 UNPACK_ROW_LENGTH:cf2 UNPACK_SKIP_ROWS:cf3 UNPACK_SKIP_PIXELS:cf4 PACK_ROW_LENGTH:d02 PACK_SKIP_ROWS:d03 PACK_SKIP_PIXELS:d04 COLOR:1800 DEPTH:1801 STENCIL:1802 RED:1903 RGB8:8051 RGBA8:8058 RGB10_A2:8059 TEXTURE_BINDING_3D:806a UNPACK_SKIP_IMAGES:806d UNPACK_IMAGE_HEIGHT:806e TEXTURE_3D:806f TEXTURE_WRAP_R:8072 MAX_3D_TEXTURE_SIZE:8073 UNSIGNED_INT_2_10_10_10_REV:8368 MAX_ELEMENTS_VERTICES:80e8 MAX_ELEMENTS_INDICES:80e9 TEXTURE_MIN_LOD:813a TEXTURE_MAX_LOD:813b TEXTURE_BASE_LEVEL:813c TEXTURE_MAX_LEVEL:813d MIN:8007 MAX:8008 DEPTH_COMPONENT24:81a6 MAX_TEXTURE_LOD_BIAS:84fd TEXTURE_COMPARE_MODE:884c TEXTURE_COMPARE_FUNC:884d CURRENT_QUERY:8865 QUERY_RESULT:8866 QUERY_RESULT_AVAILABLE:8867 STREAM_READ:88e1 STREAM_COPY:88e2 STATIC_READ:88e5 STATIC_COPY:88e6 DYNAMIC_READ:88e9 DYNAMIC_COPY:88ea MAX_DRAW_BUFFERS:8824 DRAW_BUFFER0:8825 DRAW_BUFFER1:8826 DRAW_BUFFER2:8827 DRAW_BUFFER3:8828 DRAW_BUFFER4:8829 DRAW_BUFFER5:882a DRAW_BUFFER6:882b DRAW_BUFFER7:882c DRAW_BUFFER8:882d DRAW_BUFFER9:882e DRAW_BUFFER10:882f DRAW_BUFFER11:8830 DRAW_BUFFER12:8831 DRAW_BUFFER13:8832 DRAW_BUFFER14:8833 DRAW_BUFFER15:8834 MAX_FRAGMENT_UNIFORM_COMPONENTS:8b49 MAX_VERTEX_UNIFORM_COMPONENTS:8b4a SAMPLER_3D:8b5f SAMPLER_2D_SHADOW:8b62 FRAGMENT_SHADER_DERIVATIVE_HINT:8b8b PIXEL_PACK_BUFFER:88eb PIXEL_UNPACK_BUFFER:88ec PIXEL_PACK_BUFFER_BINDING:88ed PIXEL_UNPACK_BUFFER_BINDING:88ef FLOAT_MAT2x3:8b65 FLOAT_MAT2x4:8b66 FLOAT_MAT3x2:8b67 FLOAT_MAT3x4:8b68 FLOAT_MAT4x2:8b69 FLOAT_MAT4x3:8b6a SRGB:8c40 SRGB8:8c41 SRGB8_ALPHA8:8c43 COMPARE_REF_TO_TEXTURE:884e RGBA32F:8814 RGB32F:8815 RGBA16F:881a RGB16F:881b VERTEX_ATTRIB_ARRAY_INTEGER:88fd MAX_ARRAY_TEXTURE_LAYERS:88ff MIN_PROGRAM_TEXEL_OFFSET:8904 MAX_PROGRAM_TEXEL_OFFSET:8905 MAX_VARYING_COMPONENTS:8b4b TEXTURE_2D_ARRAY:8c1a TEXTURE_BINDING_2D_ARRAY:8c1d R11F_G11F_B10F:8c3a UNSIGNED_INT_10F_11F_11F_REV:8c3b RGB9_E5:8c3d UNSIGNED_INT_5_9_9_9_REV:8c3e TRANSFORM_FEEDBACK_BUFFER_MODE:8c7f MAX_TRANSFORM_FEEDBACK_SEPARATE_COMPONENTS:8c80 TRANSFORM_FEEDBACK_VARYINGS:8c83 TRANSFORM_FEEDBACK_BUFFER_START:8c84 TRANSFORM_FEEDBACK_BUFFER_SIZE:8c85 TRANSFORM_FEEDBACK_PRIMITIVES_WRITTEN:8c88 RASTERIZER_DISCARD:8c89 MAX_TRANSFORM_FEEDBACK_INTERLEAVED_COMPONENTS:8c8a MAX_TRANSFORM_FEEDBACK_SEPARATE_ATTRIBS:8c8b INTERLEAVED_ATTRIBS:8c8c SEPARATE_ATTRIBS:8c8d TRANSFORM_FEEDBACK_BUFFER:8c8e TRANSFORM_FEEDBACK_BUFFER_BINDING:8c8f RGBA32UI:8d70 RGB32UI:8d71 RGBA16UI:8d76 RGB16UI:8d77 RGBA8UI:8d7c RGB8UI:8d7d RGBA32I:8d82 RGB32I:8d83 RGBA16I:8d88 RGB16I:8d89 RGBA8I:8d8e RGB8I:8d8f RED_INTEGER:8d94 RGB_INTEGER:8d98 RGBA_INTEGER:8d99 SAMPLER_2D_ARRAY:8dc1 SAMPLER_2D_ARRAY_SHADOW:8dc4 SAMPLER_CUBE_SHADOW:8dc5 UNSIGNED_INT_VEC2:8dc6 UNSIGNED_INT_VEC3:8dc7 UNSIGNED_INT_VEC4:8dc8 INT_SAMPLER_2D:8dca INT_SAMPLER_3D:8dcb INT_SAMPLER_CUBE:8dcc INT_SAMPLER_2D_ARRAY:8dcf UNSIGNED_INT_SAMPLER_2D:8dd2 UNSIGNED_INT_SAMPLER_3D:8dd3 UNSIGNED_INT_SAMPLER_CUBE:8dd4 UNSIGNED_INT_SAMPLER_2D_ARRAY:8dd7 DEPTH_COMPONENT32F:8cac DEPTH32F_STENCIL8:8cad FLOAT_32_UNSIGNED_INT_24_8_REV:8dad FRAMEBUFFER_ATTACHMENT_COLOR_ENCODING:8210 FRAMEBUFFER_ATTACHMENT_COMPONENT_TYPE:8211 FRAMEBUFFER_ATTACHMENT_RED_SIZE:8212 FRAMEBUFFER_ATTACHMENT_GREEN_SIZE:8213 FRAMEBUFFER_ATTACHMENT_BLUE_SIZE:8214 FRAMEBUFFER_ATTACHMENT_ALPHA_SIZE:8215 FRAMEBUFFER_ATTACHMENT_DEPTH_SIZE:8216 FRAMEBUFFER_ATTACHMENT_STENCIL_SIZE:8217 FRAMEBUFFER_DEFAULT:8218 UNSIGNED_INT_24_8:84fa DEPTH24_STENCIL8:88f0 UNSIGNED_NORMALIZED:8c17 DRAW_FRAMEBUFFER_BINDING:8ca6 READ_FRAMEBUFFER:8ca8 DRAW_FRAMEBUFFER:8ca9 READ_FRAMEBUFFER_BINDING:8caa RENDERBUFFER_SAMPLES:8cab FRAMEBUFFER_ATTACHMENT_TEXTURE_LAYER:8cd4 MAX_COLOR_ATTACHMENTS:8cdf COLOR_ATTACHMENT1:8ce1 COLOR_ATTACHMENT2:8ce2 COLOR_ATTACHMENT3:8ce3 COLOR_ATTACHMENT4:8ce4 COLOR_ATTACHMENT5:8ce5 COLOR_ATTACHMENT6:8ce6 COLOR_ATTACHMENT7:8ce7 COLOR_ATTACHMENT8:8ce8 COLOR_ATTACHMENT9:8ce9 COLOR_ATTACHMENT10:8cea COLOR_ATTACHMENT11:8ceb COLOR_ATTACHMENT12:8cec COLOR_ATTACHMENT13:8ced COLOR_ATTACHMENT14:8cee COLOR_ATTACHMENT15:8cef FRAMEBUFFER_INCOMPLETE_MULTISAMPLE:8d56 MAX_SAMPLES:8d57 HALF_FLOAT:140b RG:8227 RG_INTEGER:8228 R8:8229 RG8:822b R16F:822d R32F:822e RG16F:822f RG32F:8230 R8I:8231 R8UI:8232 R16I:8233 R16UI:8234 R32I:8235 R32UI:8236 RG8I:8237 RG8UI:8238 RG16I:8239 RG16UI:823a RG32I:823b RG32UI:823c VERTEX_ARRAY_BINDING:85b5 R8_SNORM:8f94 RG8_SNORM:8f95 RGB8_SNORM:8f96 RGBA8_SNORM:8f97 SIGNED_NORMALIZED:8f9c COPY_READ_BUFFER:8f36 COPY_WRITE_BUFFER:8f37 COPY_READ_BUFFER_BINDING:8f36 COPY_WRITE_BUFFER_BINDING:8f37 UNIFORM_BUFFER:8a11 UNIFORM_BUFFER_BINDING:8a28 UNIFORM_BUFFER_START:8a29 UNIFORM_BUFFER_SIZE:8a2a MAX_VERTEX_UNIFORM_BLOCKS:8a2b MAX_FRAGMENT_UNIFORM_BLOCKS:8a2d MAX_COMBINED_UNIFORM_BLOCKS:8a2e MAX_UNIFORM_BUFFER_BINDINGS:8a2f MAX_UNIFORM_BLOCK_SIZE:8a30 MAX_COMBINED_VERTEX_UNIFORM_COMPONENTS:8a31 MAX_COMBINED_FRAGMENT_UNIFORM_COMPONENTS:8a33 UNIFORM_BUFFER_OFFSET_ALIGNMENT:8a34 ACTIVE_UNIFORM_BLOCKS:8a36 UNIFORM_TYPE:8a37 UNIFORM_SIZE:8a38 UNIFORM_BLOCK_INDEX:8a3a UNIFORM_OFFSET:8a3b UNIFORM_ARRAY_STRIDE:8a3c UNIFORM_MATRIX_STRIDE:8a3d UNIFORM_IS_ROW_MAJOR:8a3e UNIFORM_BLOCK_BINDING:8a3f UNIFORM_BLOCK_DATA_SIZE:8a40 UNIFORM_BLOCK_ACTIVE_UNIFORMS:8a42 UNIFORM_BLOCK_ACTIVE_UNIFORM_INDICES:8a43 UNIFORM_BLOCK_REFERENCED_BY_VERTEX_SHADER:8a44 UNIFORM_BLOCK_REFERENCED_BY_FRAGMENT_SHADER:8a46 INVALID_INDEX:ffffffff MAX_VERTEX_OUTPUT_COMPONENTS:9122 MAX_FRAGMENT_INPUT_COMPONENTS:9125 MAX_SERVER_WAIT_TIMEOUT:9111 OBJECT_TYPE:9112 SYNC_CONDITION:9113 SYNC_STATUS:9114 SYNC_FLAGS:9115 SYNC_FENCE:9116 SYNC_GPU_COMMANDS_COMPLETE:9117 UNSIGNALED:9118 SIGNALED:9119 ALREADY_SIGNALED:911a TIMEOUT_EXPIRED:911b CONDITION_SATISFIED:911c WAIT_FAILED:911d SYNC_FLUSH_COMMANDS_BIT:1 VERTEX_ATTRIB_ARRAY_DIVISOR:88fe ANY_SAMPLES_PASSED:8c2f ANY_SAMPLES_PASSED_CONSERVATIVE:8d6a SAMPLER_BINDING:8919 RGB10_A2UI:906f INT_2_10_10_10_REV:8d9f TRANSFORM_FEEDBACK:8e22 TRANSFORM_FEEDBACK_PAUSED:8e23 TRANSFORM_FEEDBACK_ACTIVE:8e24 TRANSFORM_FEEDBACK_BINDING:8e25 TEXTURE_IMMUTABLE_FORMAT:912f MAX_ELEMENT_INDEX:8d6b TEXTURE_IMMUTABLE_LEVELS:82df MAX_CLIENT_WAIT_TIMEOUT_WEBGL:9247");

// --- objects ---------------------------------------------------------------
class WebGLObject { constructor(k, o) { if (k !== KEY) illegal(); hidden(this, "__rc_o", o); } }
const KINDS = {};
const kind = (code, N) => { KINDS[code] = N; return N; };
const WebGLBuffer = kind("Bu", class WebGLBuffer extends WebGLObject {}), WebGLShader = kind("Sh", class WebGLShader extends WebGLObject {});
const WebGLProgram = kind("Pr", class WebGLProgram extends WebGLObject {}), WebGLTexture = kind("Te", class WebGLTexture extends WebGLObject {});
const WebGLFramebuffer = kind("Fb", class WebGLFramebuffer extends WebGLObject {}), WebGLRenderbuffer = kind("Rb", class WebGLRenderbuffer extends WebGLObject {});
const WebGLQuery = kind("Qu", class WebGLQuery extends WebGLObject {}), WebGLSampler = kind("Sa", class WebGLSampler extends WebGLObject {});
const WebGLTransformFeedback = kind("Tf", class WebGLTransformFeedback extends WebGLObject {}), WebGLSync = kind("Sy", class WebGLSync extends WebGLObject {});
const WebGLVertexArrayObject = kind("Va", class WebGLVertexArrayObject extends WebGLObject {});
const record = (n, keys) => { const C = { [n]: class { constructor(k, v) { if (k !== KEY) illegal(); hidden(this, "__rc_v", v); } } }[n]; keys.forEach((k, i) => Object.defineProperty(C.prototype, k, { get() { return this.__rc_v[i]; }, enumerable: true, configurable: true })); return C; };
const WebGLUniformLocation = record("WebGLUniformLocation", []);
const WebGLActiveInfo = record("WebGLActiveInfo", ["name", "size", "type"]);
const WebGLShaderPrecisionFormat = record("WebGLShaderPrecisionFormat", ["rangeMin", "rangeMax", "precision"]);
class WebGLContextEvent extends Event { constructor(t, o = {}) { super(t, o); hidden(this, "__rc_msg", String(o.statusMessage || "")); } get statusMessage() { return this.__rc_msg; } }

const st = c => { const s = c && c.__rc_gl; if (!s) throw new TypeError("Illegal invocation"); return s; };
const fail = (s, e) => { if (!s.lost) H.glFail(s.id, e); };
const ENUM = 0x500, VALUE = 0x501, OPERATION = 0x502;
const make = (s, code, arg = 0) => {
  if (s.lost) return null;
  const n = H.glMake(s.id, code, arg); if (!n) return null;
  const o = new KINDS[code](KEY, { s, n, code, dead: false }); s.objects[code].set(n, o); return o;
};
const drop = (s, code, o) => {
  if (o === null || o === undefined) return;
  if (!(o instanceof KINDS[code])) throw new TypeError(`argument is not a ${KINDS[code].name}`);
  const r = o.__rc_o; if (r.s !== s) return fail(s, OPERATION); if (r.dead) return;
  r.dead = true; s.objects[code].delete(r.n); H.glDel(s.id, code, r.n);
};
// The GL name of an object argument; -1 (and an error) if it is not usable.
const nameOf = (s, code, o, need) => {
  if (o === null || o === undefined) { if (need) throw new TypeError(`argument is not a ${KINDS[code].name}`); return 0; }
  if (!(o instanceof KINDS[code])) throw new TypeError(`argument is not a ${KINDS[code].name}`);
  const r = o.__rc_o; if (r.s !== s || r.dead) { fail(s, r.s !== s ? OPERATION : code === "Pr" || code === "Sh" ? VALUE : OPERATION); return -1; }
  return r.n;
};
const find = (s, code, n) => n ? s.objects[code].get(n) || null : null;
const locOf = (s, l) => {
  if (l === null || l === undefined) return -1;
  if (!(l instanceof WebGLUniformLocation)) throw new TypeError("argument is not a WebGLUniformLocation");
  const v = l.__rc_v; if (v.p !== s.program || v.link !== v.p.__rc_o.link) { fail(s, OPERATION); return -1; }
  return v.n;
};
const lose = s => {
  if (s.lost) return; s.lost = true; H.glDrop(s.id);
  setTimeout(() => {
    const e = new WebGLContextEvent("webglcontextlost", { cancelable: true, statusMessage: "context lost" });
    s.canvas.dispatchEvent(e); s.restorable = e.defaultPrevented;
    if (s.restorable && !s.forced) restore(s);
  }, 0);
};
const restore = s => setTimeout(() => { if (!s.lost || !s.restorable || H.glNew(s.id, s.version, s.canvas.width, s.canvas.height, s.flags)) return; reset(s); s.canvas.dispatchEvent(new WebGLContextEvent("webglcontextrestored", {})); }, 0);
const reset = s => {
  const [w, h, ...ext] = H.glInfo(s.id);
  Object.assign(s, { lost: false, forced: false, w: +w, h: +h, driver: new Set(ext), objects: {}, program: null, store: {}, on: {}, formats: [], told: false });
  for (const k in KINDS) s.objects[k] = new Map();
};

// --- calls that only take numbers and objects --------------------------------
const METHODS = {}, METHODS2 = {}, NUM = {};
const V2 = new Set("beginQuery beginTransformFeedback bindBufferBase bindBufferRange bindSampler bindTransformFeedback bindVertexArray blitFramebuffer clearBufferfi copyBufferSubData copyTexSubImage3D drawArraysInstanced drawElementsInstanced drawRangeElements endQuery endTransformFeedback framebufferTextureLayer pauseTransformFeedback readBuffer renderbufferStorageMultisample resumeTransformFeedback samplerParameterf samplerParameteri texStorage2D texStorage3D uniform1ui uniform2ui uniform3ui uniform4ui uniformBlockBinding vertexAttribDivisor vertexAttribI4i vertexAttribI4ui vertexAttribIPointer".split(" "));
const NEED = new Set(["Pr", "Sh", "Sa"]);
H.glCalls().forEach((row, n) => {
  const [name, sig, ret] = row.split("|"), kinds = sig.split(" ").filter(Boolean), len = kinds.length;
  NUM[name] = n;
  const need = name !== "useProgram" && name !== "bindSampler";
  const f = { [name](...a) {
    const s = st(this); if (s.lost) return ret ? (name === "checkFramebufferStatus" ? 0x8CDD : false) : undefined;
    if (a.length < len) throw new TypeError(`${name}: ${len} arguments required, but only ${a.length} present`);
    const v = new Array(len);
    for (let i = 0; i < len; i++) {
      const k = kinds[i], x = a[i];
      if (k === "f") v[i] = +x;
      else if (k === "i") v[i] = x | 0;
      else if (k === "e") v[i] = x >>> 0;
      else if (k === "b") v[i] = x ? 1 : 0;
      else if (k === "l") v[i] = Math.trunc(+x) || 0;
      else if (k === "Ul") { if ((v[i] = locOf(s, x)) < 0) return; }
      else if ((v[i] = nameOf(s, k, x, need && NEED.has(k))) < 0) return;
    }
    const r = H.glCall(s.id, n, v);
    if (r !== r) { lose(s); return ret ? 0 : undefined; }
    if (ret) return name === "isEnabled" ? r !== 0 : r;
  } }[name];
  (V2.has(name) ? METHODS2 : METHODS)[name] = f;
});
const wrap = (M, name, after) => { const f = M[name]; M[name] = { [name](...a) { const r = f.apply(this, a); after(st(this), ...a); return r; } }[name]; };
wrap(METHODS, "useProgram", (s, p) => { if (!p || (p.__rc_o.s === s && !p.__rc_o.dead)) s.program = p || null; });
wrap(METHODS, "linkProgram", (s, p) => { p.__rc_o.link = (p.__rc_o.link || 0) + 1; p.__rc_o.uniforms = null; });
wrap(METHODS, "attachShader", (s, p, x) => { const l = p.__rc_o.shaders || (p.__rc_o.shaders = []); if (!l.includes(x)) l.push(x); });
wrap(METHODS, "detachShader", (s, p, x) => { p.__rc_o.shaders = (p.__rc_o.shaders || []).filter(y => y !== x); });
wrap(METHODS, "pixelStorei", (s, k, v) => { s.store[k] = v; });
const mark = (M, name, code, at) => wrap(M, name, (s, ...a) => { const o = a[at]; if (o && !o.__rc_o.dead) o.__rc_o.used = true; });
mark(METHODS, "bindBuffer", "Bu", 1); mark(METHODS, "bindTexture", "Te", 1); mark(METHODS, "bindFramebuffer", "Fb", 1); mark(METHODS, "bindRenderbuffer", "Rb", 1);
mark(METHODS2, "bindVertexArray", "Va", 0); mark(METHODS2, "beginQuery", "Qu", 1); mark(METHODS2, "bindTransformFeedback", "Tf", 1); mark(METHODS2, "bindBufferBase", "Bu", 2); mark(METHODS2, "bindBufferRange", "Bu", 2);

// --- data ----------------------------------------------------------------------
const bytesOf = (d, off = 0, len = 0) => {
  if (d instanceof ArrayBuffer || (typeof SharedArrayBuffer === "function" && d instanceof SharedArrayBuffer)) return new Uint8Array(d);
  if (!ArrayBuffer.isView(d)) throw new TypeError("argument is not an ArrayBufferView");
  const u = d.BYTES_PER_ELEMENT || 1, from = off * u, n = len ? len * u : d.byteLength - from;
  if (from < 0 || n < 0 || from + n > d.byteLength) return null;
  return new Uint8Array(d.buffer, d.byteOffset + from, n);
};
const list = (T, d) => d instanceof T ? d : ArrayBuffer.isView(d) ? T.from(d) : new T(d);
for (const [t, T, base] of [["f", Float32Array, 0], ["i", Int32Array, 10], ["ui", Uint32Array, 20]])
  for (const n of [1, 2, 3, 4]) {
    const name = `uniform${n}${t}v`;
    (t === "ui" ? METHODS2 : METHODS)[name] = { [name](l, d, off = 0, len = 0) {
      const s = st(this); if (s.lost) return; d = list(T, d); const at = locOf(s, l); if (at < 0) return;
      const b = bytesOf(d, off, len); if (!b) return fail(s, VALUE); H.glUni(s.id, base + n, at, false, b);
    } }[name];
  }
for (const m of ["2", "3", "4", "2x3", "2x4", "3x2", "3x4", "4x2", "4x3"]) {
  const name = `uniformMatrix${m}fv`, k = 100 + 10 * m[0] + +(m[2] || m[0]);
  (m[2] ? METHODS2 : METHODS)[name] = { [name](l, t, d, off = 0, len = 0) {
    const s = st(this); if (s.lost) return; d = list(Float32Array, d); const at = locOf(s, l); if (at < 0) return;
    if (t && s.version === 1) return fail(s, VALUE);
    const b = bytesOf(d, off, len); if (!b) return fail(s, VALUE); H.glUni(s.id, k, at, !!t, b);
  } }[name];
}
for (const n of [1, 2, 3, 4]) { const name = `vertexAttrib${n}fv`; METHODS[name] = { [name](i, v) { if (v.length < n) return fail(st(this), VALUE); METHODS[`vertexAttrib${n}f`].call(this, i, ...Array.prototype.slice.call(v, 0, n)); } }[name]; }
for (const t of ["i", "ui"]) { const name = `vertexAttribI4${t}v`; METHODS2[name] = { [name](i, v) { if (v.length < 4) return fail(st(this), VALUE); METHODS2[`vertexAttribI4${t}`].call(this, i, ...Array.prototype.slice.call(v, 0, 4)); } }[name]; }
["f", "i", "ui"].forEach((t, k) => { const name = `clearBuffer${t}v`; METHODS2[name] = { [name](b, i, v, off = 0) { const s = st(this); if (!s.lost) H.glClearB(s.id, k, b >>> 0, i | 0, Array.prototype.slice.call(v, off, off + 4).map(Number)); } }[name]; });

// texImage and friends: `n` numbers, then the pixels. The short forms take
// the size from the image.
const pixels = (s, mode, a, src, off) => {
  if (src === null || src === undefined) return H.glTexIm(s.id, mode, a, null, -1);
  if (typeof src === "number") return H.glTexIm(s.id, mode, a, null, src);
  if (ArrayBuffer.isView(src)) { const b = bytesOf(src, off); return b ? H.glTexIm(s.id, mode, a, b, -1) : fail(s, OPERATION); }
  image(s, mode, a, src);
};
const image = (s, mode, a, src) => {
  const at = mode & 1 ? 4 + (mode >> 1) : 3;
  if (src instanceof P.G.ImageData) {
    if (!a[at]) { a[at] = src.width; a[at + 1] = src.height; }
    return H.glTexPx(s.id, mode, a, new Uint8Array(src.data.buffer, src.data.byteOffset, src.data.byteLength), src.width, src.height);
  }
  const f = cvSource(src); if (!f) return;
  if (!a[at]) { a[at] = f[2]; a[at + 1] = f[3]; }
  if (!H.glTexSrc(s.id, mode, a, f[0], f[1], f[2], f[3])) throw new DOMException("The image is from another site and may not be read.", "SecurityError");
};
const ints = (a, n) => a.slice(0, n).map(v => +v || 0);
Object.assign(METHODS, {
  texImage2D(...a) { const s = st(this); if (s.lost) return; if (a.length === 6) return image(s, 0, [...ints(a, 3), 0, 0, 0, ...a.slice(3, 5).map(Number)], a[5]); if (a.length < 9) throw new TypeError("texImage2D: wrong number of arguments"); pixels(s, 0, ints(a, 8), a[8], a[9]); },
  texSubImage2D(...a) { const s = st(this); if (s.lost) return; if (a.length === 7) return image(s, 1, [...ints(a, 4), 0, 0, ...a.slice(4, 6).map(Number)], a[6]); if (a.length < 9) throw new TypeError("texSubImage2D: wrong number of arguments"); pixels(s, 1, ints(a, 8), a[8], a[9]); },
  compressedTexImage2D(...a) { packed(st(this), 4, a, 6); }, compressedTexSubImage2D(...a) { packed(st(this), 5, a, 7); },
  bufferData(t, d, usage, off = 0, len = 0) {
    const s = st(this); if (s.lost) return; if (d === null || d === undefined) return fail(s, VALUE);
    if (typeof d !== "object") return H.glBufData(s.id, t >>> 0, +d || 0, null, usage >>> 0);
    const b = bytesOf(d, off, len); if (!b) return fail(s, VALUE); H.glBufData(s.id, t >>> 0, 0, b, usage >>> 0);
  },
  bufferSubData(t, at, d, off = 0, len = 0) { const s = st(this); if (s.lost) return; const b = bytesOf(d, off, len); if (!b) return fail(s, VALUE); H.glBufSub(s.id, t >>> 0, +at || 0, b); },
  readPixels(x, y, w, h, f, t, d, off = 0) {
    H.used("canvas");
    const s = st(this); if (s.lost) return; const a = [x | 0, y | 0, w | 0, h | 0, f >>> 0, t >>> 0];
    if (typeof d === "number") return H.glRead(s.id, a, null, d); if (!d) return fail(s, VALUE);
    const b = bytesOf(d, off); if (!b) return fail(s, VALUE); H.glRead(s.id, a, b, -1);
  },
});
const packed = (s, mode, a, n) => {
  if (s.lost) return; const d = a[n];
  if (typeof d === "number") return fail(s, OPERATION); // from a buffer
  const b = bytesOf(d, a[n + 1] || 0, a[n + 2] || 0); if (!b) return fail(s, VALUE); H.glTexIm(s.id, mode, ints(a, n), b, -1);
};
Object.assign(METHODS2, {
  texImage3D(...a) { const s = st(this); if (!s.lost) pixels(s, 2, ints(a, 9), a[9], a[10]); },
  texSubImage3D(...a) { const s = st(this); if (!s.lost) pixels(s, 3, ints(a, 10), a[10], a[11]); },
  compressedTexImage3D(...a) { packed(st(this), 6, a, 7); }, compressedTexSubImage3D(...a) { packed(st(this), 7, a, 9); },
  getBufferSubData(t, at, d, off = 0, len = 0) { const s = st(this); if (s.lost) return; const b = bytesOf(d, off, len); if (!b) return fail(s, VALUE); H.glReadBuf(s.id, t >>> 0, +at || 0, b); },
  drawBuffers(v) { const s = st(this); if (!s.lost) H.glDrawB(s.id, Array.from(v, x => x >>> 0)); },
});

// --- objects and questions -------------------------------------------------------
for (const [n, code, M] of [["Buffer", "Bu", METHODS], ["Texture", "Te", METHODS], ["Framebuffer", "Fb", METHODS], ["Renderbuffer", "Rb", METHODS], ["Program", "Pr", METHODS], ["Shader", "Sh", METHODS],
  ["Query", "Qu", METHODS2], ["Sampler", "Sa", METHODS2], ["TransformFeedback", "Tf", METHODS2], ["VertexArray", "Va", METHODS2], ["Sync", "Sy", METHODS2]]) {
  if (code === "Sh") M.createShader = function createShader(t) { return make(st(this), code, t >>> 0); };
  else if (code !== "Sy") M["create" + n] = { ["create" + n]() { return make(st(this), code); } }["create" + n];
  M["delete" + n] = { ["delete" + n](o) { drop(st(this), code, o); } }["delete" + n];
  // Names become objects when first bound.
  const late = !["Pr", "Sh", "Sa", "Sy"].includes(code);
  M["is" + n] = { ["is" + n](o) { const s = st(this); return !s.lost && o instanceof KINDS[code] && o.__rc_o.s === s && !o.__rc_o.dead && (!late || !!o.__rc_o.used); } }["is" + n];
}
const PARAM = {}, put = (how, codes) => { for (const c of codes.split(" ")) PARAM[parseInt(c, 16)] = how; };
put("i", "84E0 D55 D54 D53 D52 D56 D57 80CA 80C8 8009 883D 80CB 80C9 B45 B74 B46 8192 8B9B 8B9A 8B4D 851C 8DFD 84E8 8872 D33 8DFC 8869 8B4C 8DFB D05 80A8 80A9 B91 B94 B92 B95 B96 B97 8801 8800 8802 8803 8CA3 D50 CF5 8B8B");
put("i2", "8073 88FF 8CDF 8824 80E9 80E8 9125 8A2D 8B49 8905 8904 8D57 8C8A 8C8B 8C80 8A2F 8B4B 9122 8A2B 8B4A 8A2E 8A34 D02 D03 D04 CF2 CF3 CF4 806E 806D C02 8825 8826 8827 8828 8829 882A 882B 882C 882D 882E 882F 8830 8831 8832 8833 8834");
put("u", "B93 B98 8CA4 8CA5"); put("b", "BE2 B44 B71 BD0 8037 809E 80A0 C11 B90 B72 80AB"); put("b2", "8C89 8E24 8E23"); put("b4", "C23");
put("f", "B73 B21 8038 2A00 80AA 84FF"); put("f2", "84FD"); put("F2", "846E 846D B70"); put("F4", "8005 C22"); put("I2", "D3A"); put("I4", "C10 BA2"); put("L", "8D6B 8A33 8A31 8A30");
put("Bu", "8894 8895"); put("Bu2", "8F36 8F37 88ED 88EF 8C8F 8A28"); put("Pr", "8B8D"); put("Fb", "8CA6"); put("Fb2", "8CAA"); put("Rb", "8CA7"); put("Te", "8069 8514"); put("Te2", "806A 8C1D"); put("Sa2", "8919"); put("Tf2", "8E25"); put("Va", "85B5");
const actives = (s, p) => {
  const r = p.__rc_o; if (r.uniforms) return r.uniforms;
  const n = H.glGet(s.id, "program", r.n, 0x8B86, 0)[0] || 0, o = {};
  for (let i = 0; i < n; i++) { const a = H.glActive(s.id, "uniform", r.n, i); if (a.length) o[a[0].replace(/\[0\]$/, "")] = +a[2]; }
  return r.uniforms = o;
};
const info = (s, what, p, i) => { if (s.lost) return null; const n = nameOf(s, "Pr", p, true); if (n < 0) return null; const a = H.glActive(s.id, what, n, i >>> 0); return a.length ? new WebGLActiveInfo(KEY, [a[0], +a[1], +a[2]]) : null; };
const ask = (s, what, a = 0, b = 0, c = 0) => H.glGet(s.id, what, a >>> 0, b >>> 0, c >>> 0);
Object.assign(METHODS, {
  getError() { const s = st(this); if (s.lost) { const e = s.told ? 0 : 0x9242; s.told = true; return e; } return H.glErr(s.id); },
  isContextLost() { const s = st(this); if (!s.lost && H.glLost(s.id)) lose(s); return s.lost; },
  getContextAttributes() { const s = st(this); return s.lost ? null : { ...s.attributes }; },
  shaderSource(x, src) { const s = st(this); if (s.lost) return; const n = nameOf(s, "Sh", x, true); if (n < 0) return; x.__rc_o.source = String(src); H.glSource(s.id, n, String(src)); },
  getShaderSource(x) { const s = st(this); return s.lost || nameOf(s, "Sh", x, true) < 0 ? null : x.__rc_o.source || ""; },
  getShaderInfoLog(x) { const s = st(this); if (s.lost) return null; const n = nameOf(s, "Sh", x, true); return n < 0 ? null : H.glText(s.id, "shader", n, 0); },
  getProgramInfoLog(x) { const s = st(this); if (s.lost) return null; const n = nameOf(s, "Pr", x, true); return n < 0 ? null : H.glText(s.id, "program", n, 0); },
  getShaderParameter(x, w) { const s = st(this); if (s.lost) return null; const n = nameOf(s, "Sh", x, true); if (n < 0) return null; if (w !== 0x8B4F && w !== 0x8B80 && w !== 0x8B81) { fail(s, ENUM); return null; } const v = ask(s, "shader", n, w)[0]; return w === 0x8B4F ? v : v !== 0; },
  getProgramParameter(x, w) {
    const s = st(this); if (s.lost) return null; const n = nameOf(s, "Pr", x, true); if (n < 0) return null;
    if (![0x8B80, 0x8B82, 0x8B83, 0x8B85, 0x8B86, 0x8B89].includes(w) && !(s.version === 2 && [0x8C7F, 0x8C83, 0x8A36].includes(w))) { fail(s, ENUM); return null; }
    const v = ask(s, "program", n, w)[0]; return w < 0x8B84 && w >= 0x8B80 ? v !== 0 : v;
  },
  getAttachedShaders(p) { const s = st(this); return s.lost || nameOf(s, "Pr", p, true) < 0 ? null : (p.__rc_o.shaders || []).slice(); },
  getActiveAttrib(p, i) { return info(st(this), "attrib", p, i); }, getActiveUniform(p, i) { return info(st(this), "uniform", p, i); },
  getAttribLocation(p, name) { const s = st(this); if (s.lost) return -1; const n = nameOf(s, "Pr", p, true); return n < 0 ? -1 : H.glLoc(s.id, "attrib", n, String(name), 0); },
  bindAttribLocation(p, i, name) { const s = st(this); if (s.lost) return; const n = nameOf(s, "Pr", p, true); if (n < 0) return; if (/^(gl_|webgl_|_webgl_)/.test(name)) return fail(s, OPERATION); H.glLoc(s.id, "bind", n, String(name), i >>> 0); },
  getUniformLocation(p, name) {
    const s = st(this); if (s.lost) return null; const n = nameOf(s, "Pr", p, true); if (n < 0) return null;
    name = String(name); const at = H.glLoc(s.id, "uniform", n, name, 0); return at < 0 ? null : new WebGLUniformLocation(KEY, { p, link: p.__rc_o.link, n: at, name });
  },
  getUniform(p, l) {
    const s = st(this); if (s.lost) return null; const n = nameOf(s, "Pr", p, true); if (n < 0) return null;
    if (!(l instanceof WebGLUniformLocation)) throw new TypeError("argument is not a WebGLUniformLocation");
    const v = l.__rc_v; if (v.p !== p || v.link !== p.__rc_o.link) { fail(s, OPERATION); return null; }
    const t = actives(s, p)[v.name.replace(/\[\d+\]$/, "")], get = (w, n2) => ask(s, w, n, v.n).slice(0, n2);
    const M = { 0x8B5A: 4, 0x8B5B: 9, 0x8B5C: 16, 0x8B65: 6, 0x8B66: 8, 0x8B67: 6, 0x8B68: 12, 0x8B69: 8, 0x8B6A: 12, 0x8B50: 2, 0x8B51: 3, 0x8B52: 4 };
    if (t === 0x1406) return get("uniformf", 1)[0]; if (M[t]) return new Float32Array(get("uniformf", M[t]));
    if (t >= 0x8B53 && t <= 0x8B55) return new Int32Array(get("uniformi", t - 0x8B51)); if (t >= 0x8B57 && t <= 0x8B59) return get("uniformi", t - 0x8B55).map(Boolean);
    if (t === 0x8B56) return get("uniformi", 1)[0] !== 0; if (t === 0x1405) return get("uniformu", 1)[0]; if (t >= 0x8DC6 && t <= 0x8DC8) return new Uint32Array(get("uniformu", t - 0x8DC4));
    return get("uniformi", 1)[0];
  },
  getParameter(w) {
    const s = st(this), two = s.version === 2; if (s.lost) return null;
    switch (w) {
      // As Firefox answers when it resists fingerprinting.
      case 0x1F00: case 0x1F01: return "Mozilla";
      case 0x1F02: return two ? "WebGL 2.0" : "WebGL 1.0"; case 0x8B8C: return two ? "WebGL GLSL ES 3.00" : "WebGL GLSL ES 1.0";
      case 0x9240: case 0x9241: return !!s.store[w]; case 0x9243: return s.store[w] === undefined ? 0x9244 : s.store[w];
      case 0x86A3: return new Uint32Array(s.formats || []); case 0x9111: case 0x9247: return 0;
    }
    let how = PARAM[w];
    if (!how || (/^[a-zA-Z]+2$/.test(how) && !/^[FI]2$/.test(how) && !two) || (w === 0x85B5 && !two && !s.on.OES_vertex_array_object) || (w === 0x8B8B && !two && !s.on.OES_standard_derivatives) || (w === 0x84FF && !s.on.EXT_texture_filter_anisotropic)) {
      if (!((w >= 0x8825 && w <= 0x8834) || w === 0x8824 || w === 0x8CDF) || !s.on.WEBGL_draw_buffers) { fail(s, ENUM); return null; }
    }
    if (/^[ibf]2$|^[A-Z][a-z]2$/.test(how)) how = how.slice(0, -1);
    const g = (k, n) => ask(s, k, w).slice(0, n);
    switch (how) {
      case "i": { const v = g("int", 1)[0]; return (w === 0xC02 || w === 0x8825) && v === 0x8CE0 && !ask(s, "int", w === 0xC02 ? 0x8CAA : 0x8CA6)[0] ? 0x405 : v; }
      case "u": return g("int", 1)[0] >>> 0; case "b": return g("int", 1)[0] !== 0; case "b4": return g("int", 4).map(Boolean);
      case "f": return g("float", 1)[0]; case "F2": return new Float32Array(g("float", 2)); case "F4": return new Float32Array(g("float", 4));
      case "I2": return new Int32Array(g("int", 2)); case "I4": return new Int32Array(g("int", 4)); case "L": return g("long", 1)[0];
      default: return find(s, how, g("int", 1)[0]);
    }
  },
  getTexParameter(t, w) { const s = st(this); if (s.lost) return null; if (w === 0x813A || w === 0x813B || w === 0x84FE) return ask(s, "texf", t, w)[0]; const v = ask(s, "tex", t, w)[0]; return w === 0x912F ? v !== 0 : v; },
  getBufferParameter(t, w) { const s = st(this); if (s.lost) return null; if (w !== 0x8764 && w !== 0x8765) { fail(s, ENUM); return null; } return ask(s, "buffer", t, w)[0]; },
  getRenderbufferParameter(t, w) { const s = st(this); return s.lost ? null : ask(s, "renderbuffer", t, w)[0]; },
  getFramebufferAttachmentParameter(t, a, w) { const s = st(this); if (s.lost) return null; const v = ask(s, "attachment", t, a, w)[0]; if (w !== 0x8CD1) return v; return find(s, ask(s, "attachment", t, a, 0x8CD0)[0] === 0x1702 ? "Te" : "Rb", v); },
  getVertexAttrib(i, w) {
    const s = st(this); if (s.lost) return null; if (w === 0x8626) return new Float32Array(ask(s, "attribf", i)); if (w === 0x889F) return find(s, "Bu", ask(s, "attribBuffer", i)[0]);
    const v = ask(s, "attrib", i, w)[0]; return w === 0x8622 || w === 0x886A || w === 0x88FD ? v !== 0 : v === undefined ? null : v;
  },
  getVertexAttribOffset(i, w) { const s = st(this); return s.lost ? 0 : ask(s, "attribOffset", i)[0]; },
  getShaderPrecisionFormat(a, b) { const s = st(this); if (s.lost) return null; const v = ask(s, "precision", a, b); return new WebGLShaderPrecisionFormat(KEY, v.slice(0, 3)); },
  getSupportedExtensions() { const s = st(this); return s.lost ? null : Object.keys(EXT).filter(n => offered(s, n)); },
  getExtension(n) {
    const s = st(this); if (s.lost) return null; n = Object.keys(EXT).find(k => k.toLowerCase() === String(n).toLowerCase()); if (!n || !offered(s, n)) return null;
    if (s.on[n]) return s.on[n];
    const o = Object.create(Object.create(Object.prototype, { [Symbol.toStringTag]: { value: n, configurable: true } }));
    const [, , consts, fill] = EXT[n]; if (consts) for (const [k, v] of names(consts)) { Object.defineProperty(o, k, { value: v, enumerable: true }); if (/^COMPRESSED/.test(k)) (s.formats || (s.formats = [])).push(v); }
    if (fill) fill(o, this, s); return s.on[n] = o;
  },
  makeXRCompatible() { return Promise.resolve(); },
});
Object.assign(METHODS2, {
  getFragDataLocation(p, name) { const s = st(this), n = s.lost ? -1 : nameOf(s, "Pr", p, true); return n < 0 ? -1 : H.glLoc(s.id, "frag", n, String(name), 0); },
  getUniformBlockIndex(p, name) { const s = st(this), n = s.lost ? -1 : nameOf(s, "Pr", p, true); return n < 0 ? 0xFFFFFFFF : H.glLoc(s.id, "block", n, String(name), 0); },
  getUniformIndices(p, l) { const s = st(this), n = s.lost ? -1 : nameOf(s, "Pr", p, true); return n < 0 ? null : Array.from(l, x => H.glLoc(s.id, "index", n, String(x), 0)); },
  getActiveUniforms(p, l, w) { const s = st(this), n = s.lost ? -1 : nameOf(s, "Pr", p, true); if (n < 0) return null; return Array.from(l, i => { const v = ask(s, "uniforms", n, i, w)[0]; return w === 0x8A3E ? v !== 0 : v; }); },
  getActiveUniformBlockParameter(p, i, w) { const s = st(this), n = s.lost ? -1 : nameOf(s, "Pr", p, true); if (n < 0) return null; const v = ask(s, "block", n, i, w); return w === 0x8A43 ? new Uint32Array(v) : w === 0x8A44 || w === 0x8A46 ? v[0] !== 0 : v[0]; },
  getActiveUniformBlockName(p, i) { const s = st(this), n = s.lost ? -1 : nameOf(s, "Pr", p, true); return n < 0 ? null : H.glText(s.id, "block", n, i >>> 0); },
  transformFeedbackVaryings(p, l, mode) { const s = st(this), n = s.lost ? -1 : nameOf(s, "Pr", p, true); if (n >= 0) H.glVary(s.id, n, Array.from(l, String), mode >>> 0); },
  getTransformFeedbackVarying(p, i) { return info(st(this), "varying", p, i); },
  getQuery(t, w) { const s = st(this); return s.lost ? null : find(s, "Qu", ask(s, "query", t, w)[0]); },
  getQueryParameter(q, w) { const s = st(this), n = s.lost ? -1 : nameOf(s, "Qu", q, true); if (n < 0) return null; const v = ask(s, "queryObject", n, w)[0]; return w === 0x8867 ? v !== 0 : v; },
  getSamplerParameter(x, w) { const s = st(this), n = s.lost ? -1 : nameOf(s, "Sa", x, true); return n < 0 ? null : ask(s, w === 0x813A || w === 0x813B || w === 0x84FE ? "samplerf" : "sampler", n, w)[0]; },
  getIndexedParameter(t, i) { const s = st(this); if (s.lost) return null; if (t === 0x8A28 || t === 0x8C8F) return find(s, "Bu", ask(s, "indexed", t, i)[0]); return ask(s, "indexedLong", t, i)[0]; },
  getInternalformatParameter(t, f, w) { const s = st(this); return s.lost ? null : new Int32Array(ask(s, "format", t, f, w)); },
  fenceSync(c, f) { const s = st(this); if (c !== 0x9117 || f) { fail(s, c !== 0x9117 ? ENUM : VALUE); return null; } return make(s, "Sy"); },
  clientWaitSync(y, f, t) { const s = st(this), n = s.lost ? -1 : nameOf(s, "Sy", y, true); return n < 0 ? 0x911D : H.glFence(s.id, n, f >>> 0, Math.max(0, +t || 0)); },
  waitSync() {},
  getSyncParameter(y, w) { const s = st(this), n = s.lost ? -1 : nameOf(s, "Sy", y, true); if (n < 0) return null; return w === 0x9112 ? 0x9116 : w === 0x9113 ? 0x9117 : w === 0x9115 ? 0 : H.glFence(s.id, n, 0, -1); },
  // Contents may be kept.
  invalidateFramebuffer() {}, invalidateSubFramebuffer() {},
});

// --- extensions: [versions, what the driver needs (any of; "" for ES 3)], constants, functions ---
const alias = (o, gl, map) => { for (const k in map) Object.defineProperty(o, k, { value: { [k](...a) { return METHODS2[map[k]].apply(gl, a); } }[k], enumerable: true }); };
const S3TC = "COMPRESSED_RGB_S3TC_DXT1_EXT:83F0 COMPRESSED_RGBA_S3TC_DXT1_EXT:83F1 COMPRESSED_RGBA_S3TC_DXT3_EXT:83F2 COMPRESSED_RGBA_S3TC_DXT5_EXT:83F3";
const ASTC = ["4x4", "5x4", "5x5", "6x5", "6x6", "8x5", "8x6", "8x8", "10x5", "10x6", "10x8", "10x10", "12x10", "12x12"].map((n, i) => `COMPRESSED_RGBA_ASTC_${n}_KHR:${(0x93B0 + i).toString(16)} COMPRESSED_SRGB8_ALPHA8_ASTC_${n}_KHR:${(0x93D0 + i).toString(16)}`).join(" ");
const EXT = {
  ANGLE_instanced_arrays: [1, "", "VERTEX_ATTRIB_ARRAY_DIVISOR_ANGLE:88FE", (o, gl) => alias(o, gl, { drawArraysInstancedANGLE: "drawArraysInstanced", drawElementsInstancedANGLE: "drawElementsInstanced", vertexAttribDivisorANGLE: "vertexAttribDivisor" })],
  EXT_blend_minmax: [1, "", "MIN_EXT:8007 MAX_EXT:8008"],
  EXT_color_buffer_float: [2, "GL_EXT_color_buffer_float"],
  EXT_color_buffer_half_float: [3, "GL_EXT_color_buffer_half_float GL_EXT_color_buffer_float", "RGBA16F_EXT:881A RGB16F_EXT:881B FRAMEBUFFER_ATTACHMENT_COMPONENT_TYPE_EXT:8211 UNSIGNED_NORMALIZED_EXT:8C17"],
  EXT_float_blend: [3, "GL_EXT_float_blend"],
  EXT_frag_depth: [1, "GL_EXT_frag_depth"],
  EXT_sRGB: [1, "GL_EXT_sRGB", "SRGB_EXT:8C40 SRGB_ALPHA_EXT:8C42 SRGB8_ALPHA8_EXT:8C43 FRAMEBUFFER_ATTACHMENT_COLOR_ENCODING_EXT:8210"],
  EXT_shader_texture_lod: [1, "GL_EXT_shader_texture_lod"],
  EXT_texture_compression_bptc: [3, "GL_EXT_texture_compression_bptc", "COMPRESSED_RGBA_BPTC_UNORM_EXT:8E8C COMPRESSED_SRGB_ALPHA_BPTC_UNORM_EXT:8E8D COMPRESSED_RGB_BPTC_SIGNED_FLOAT_EXT:8E8E COMPRESSED_RGB_BPTC_UNSIGNED_FLOAT_EXT:8E8F"],
  EXT_texture_compression_rgtc: [3, "GL_EXT_texture_compression_rgtc", "COMPRESSED_RED_RGTC1_EXT:8DBB COMPRESSED_SIGNED_RED_RGTC1_EXT:8DBC COMPRESSED_RED_GREEN_RGTC2_EXT:8DBD COMPRESSED_SIGNED_RED_GREEN_RGTC2_EXT:8DBE"],
  EXT_texture_filter_anisotropic: [3, "GL_EXT_texture_filter_anisotropic", "TEXTURE_MAX_ANISOTROPY_EXT:84FE MAX_TEXTURE_MAX_ANISOTROPY_EXT:84FF"],
  EXT_texture_norm16: [2, "GL_EXT_texture_norm16", "R16_EXT:822A RG16_EXT:822C RGB16_EXT:8054 RGBA16_EXT:805B R16_SNORM_EXT:8F98 RG16_SNORM_EXT:8F99 RGB16_SNORM_EXT:8F9A RGBA16_SNORM_EXT:8F9B"],
  OES_element_index_uint: [1, " GL_OES_element_index_uint"],
  OES_fbo_render_mipmap: [1, " GL_OES_fbo_render_mipmap"],
  OES_standard_derivatives: [1, "GL_OES_standard_derivatives", "FRAGMENT_SHADER_DERIVATIVE_HINT_OES:8B8B"],
  OES_texture_float: [1, " GL_OES_texture_float"],
  OES_texture_float_linear: [3, "GL_OES_texture_float_linear"],
  OES_texture_half_float: [1, " GL_OES_texture_half_float", "HALF_FLOAT_OES:8D61"],
  OES_texture_half_float_linear: [1, " GL_OES_texture_half_float_linear"],
  OES_vertex_array_object: [1, "", "VERTEX_ARRAY_BINDING_OES:85B5", (o, gl) => alias(o, gl, { createVertexArrayOES: "createVertexArray", deleteVertexArrayOES: "deleteVertexArray", isVertexArrayOES: "isVertexArray", bindVertexArrayOES: "bindVertexArray" })],
  WEBGL_color_buffer_float: [1, "GL_EXT_color_buffer_float", "RGBA32F_EXT:8814 RGB32F_EXT:8815 FRAMEBUFFER_ATTACHMENT_COMPONENT_TYPE_EXT:8211 UNSIGNED_NORMALIZED_EXT:8C17"],
  WEBGL_compressed_texture_astc: [3, "GL_KHR_texture_compression_astc_ldr", ASTC, o => Object.defineProperty(o, "getSupportedProfiles", { value: function getSupportedProfiles() { return ["ldr"]; }, enumerable: true })],
  WEBGL_compressed_texture_etc: [3, "", "COMPRESSED_R11_EAC:9270 COMPRESSED_SIGNED_R11_EAC:9271 COMPRESSED_RG11_EAC:9272 COMPRESSED_SIGNED_RG11_EAC:9273 COMPRESSED_RGB8_ETC2:9274 COMPRESSED_SRGB8_ETC2:9275 COMPRESSED_RGB8_PUNCHTHROUGH_ALPHA1_ETC2:9276 COMPRESSED_SRGB8_PUNCHTHROUGH_ALPHA1_ETC2:9277 COMPRESSED_RGBA8_ETC2_EAC:9278 COMPRESSED_SRGB8_ALPHA8_ETC2_EAC:9279"],
  WEBGL_compressed_texture_etc1: [3, "GL_OES_compressed_ETC1_RGB8_texture", "COMPRESSED_RGB_ETC1_WEBGL:8D64"],
  WEBGL_compressed_texture_s3tc: [3, "GL_EXT_texture_compression_s3tc", S3TC],
  WEBGL_compressed_texture_s3tc_srgb: [3, "GL_EXT_texture_compression_s3tc_srgb", "COMPRESSED_SRGB_S3TC_DXT1_EXT:8C4C COMPRESSED_SRGB_ALPHA_S3TC_DXT1_EXT:8C4D COMPRESSED_SRGB_ALPHA_S3TC_DXT3_EXT:8C4E COMPRESSED_SRGB_ALPHA_S3TC_DXT5_EXT:8C4F"],
  WEBGL_depth_texture: [1, " GL_OES_depth_texture", "UNSIGNED_INT_24_8_WEBGL:84FA"],
  WEBGL_draw_buffers: [1, "GL_EXT_draw_buffers", "MAX_COLOR_ATTACHMENTS_WEBGL:8CDF MAX_DRAW_BUFFERS_WEBGL:8824 " + Array.from({ length: 16 }, (_, i) => `COLOR_ATTACHMENT${i}_WEBGL:${(0x8CE0 + i).toString(16)} DRAW_BUFFER${i}_WEBGL:${(0x8825 + i).toString(16)}`).join(" "), (o, gl) => alias(o, gl, { drawBuffersWEBGL: "drawBuffers" })],
  WEBGL_lose_context: [3, "always", null, (o, gl, s) => {
    hidden(o, "loseContext", function loseContext() { if (s.lost) return fail(s, OPERATION); s.forced = true; lose(s); });
    hidden(o, "restoreContext", function restoreContext() { if (s.lost) restore(s); });
  }],
};
// The driver's compressed formats differ from desktop ES 3's guarantee, so
// ETC2 is only offered where hardware has it (ASTC goes along with it).
const offered = (s, n) => {
  const [versions, need] = EXT[n]; if (!(versions & s.version)) return false; if (need === "always") return true;
  if (n === "WEBGL_compressed_texture_etc") return s.es3 && s.driver.has("GL_KHR_texture_compression_astc_ldr");
  return (/^( |$)/.test(need) && s.es3) || need.split(" ").some(x => x && s.driver.has(x));
};

// --- contexts ----------------------------------------------------------------------
class WebGLRenderingContext { constructor(k, s) { if (k !== KEY) illegal(); hidden(this, "__rc_gl", s); } }
class WebGL2RenderingContext { constructor(k, s) { if (k !== KEY) illegal(); hidden(this, "__rc_gl", s); } }
const fill = (C, consts, ...methods) => {
  for (const [k, value] of consts) for (const o of [C, C.prototype]) Object.defineProperty(o, k, { value, enumerable: true });
  for (const M of methods) for (const k in M) Object.defineProperty(C.prototype, k, { value: M[k], writable: true, enumerable: true, configurable: true });
  const get = (k, f, set) => Object.defineProperty(C.prototype, k, { get() { return f(st(this)); }, set, enumerable: true, configurable: true });
  get("canvas", s => s.canvas); get("drawingBufferWidth", s => s.w); get("drawingBufferHeight", s => s.h);
  get("drawingBufferColorSpace", () => "srgb", () => {}); get("unpackColorSpace", () => "srgb", () => {});
};
fill(WebGLRenderingContext, C1, METHODS); fill(WebGL2RenderingContext, C1.concat(C2), METHODS, METHODS2);

const create = (canvas, id, version, o) => {
  o = Object(o); const on = (k, d) => o[k] === undefined ? d : !!o[k];
  const attributes = { alpha: on("alpha", true), antialias: on("antialias", true), depth: on("depth", true), failIfMajorPerformanceCaveat: on("failIfMajorPerformanceCaveat", false),
    powerPreference: ["low-power", "high-performance"].includes(o.powerPreference) ? o.powerPreference : "default", premultipliedAlpha: on("premultipliedAlpha", true), preserveDrawingBuffer: on("preserveDrawingBuffer", false), stencil: on("stencil", false) };
  const flags = ["alpha", "depth", "stencil", "antialias", "premultipliedAlpha", "preserveDrawingBuffer"].reduce((n, k, i) => n | (attributes[k] ? 1 << i : 0), 0);
  const why = H.permitNow("webgl") ? H.glNew(id, version, canvas.width, canvas.height, flags) : "WebGL is not allowed for this site";
  if (why) { canvas.dispatchEvent(new WebGLContextEvent("webglcontextcreationerror", { statusMessage: why })); return null; }
  const s = { id, canvas, version, attributes, flags, es3: H.glEs3(id) }; reset(s);
  return new (version === 2 ? WebGL2RenderingContext : WebGLRenderingContext)(KEY, s);
};
// The canvas got another size.
const resize = c => { const s = c.__rc_gl; if (s.lost) return; [s.w, s.h] = H.glSize(s.id, s.canvas.width, s.canvas.height); };
return { create, resize, classes: { WebGLRenderingContext, WebGL2RenderingContext, WebGLActiveInfo, WebGLBuffer, WebGLContextEvent, WebGLFramebuffer, WebGLObject, WebGLProgram, WebGLQuery, WebGLRenderbuffer,
  WebGLSampler, WebGLShader, WebGLShaderPrecisionFormat, WebGLSync, WebGLTexture, WebGLTransformFeedback, WebGLUniformLocation, WebGLVertexArrayObject } };

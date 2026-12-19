# Shaders

`common.*.glsl` hold the shared shader logic for every GPU backend. The
OpenGL/GLES backend adds a version header at runtime. The Vulkan SPIR-V
binaries (`vk.*.spv`) are checked in, so building doesn't need a shader
compiler. Regenerate them after changing a shader:

    glslangValidator -V vk.vert -o vk.vert.spv
    glslangValidator -V vk.frag -o vk.frag.spv

The software renderer (`src/soft.rs`) mirrors `common.frag.glsl` in Rust and
must be kept in sync with it.

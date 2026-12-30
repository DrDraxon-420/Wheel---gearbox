#!/bin/sh
# Compiles smoke.hlsl to the .dxil files (Direct3D 12: jaxe) and .spv files (Vulkan: WingVIn) the mod carries. Needs
# Microsoft's dxc (DirectXShaderCompiler, 1.9 was used) as $DXC or on the path. Only needed after a change to smoke.hlsl;
# building the mod does not need it.
set -e
cd "$(dirname "$0")"
passes="Advect Curl Confine Diverge Red Black Project Guess Carry Trail FineBricks WideBricks Noise Light Ambient March Compose"
for pass in $passes; do
    "${DXC:-dxc}" -nologo -T cs_6_0 -E "$pass" -O3 -Qstrip_debug -Qstrip_reflect -Fo "$pass.dxil" smoke.hlsl
done
# Vulkan: b0 is binding 0, t0 to t16 are 1 to 17, u0 and u1 are 18 and 19, s0 is 20 (src/smoke_vk.rs).
for pass in $passes Pack; do
    "${DXC:-dxc}" -nologo -T cs_6_0 -E "$pass" -O3 -spirv -fspv-target-env=vulkan1.1 -fvk-use-dx-layout \
        -fvk-t-shift 1 0 -fvk-u-shift 18 0 -fvk-s-shift 20 0 -Fo "$pass.spv" smoke.hlsl
done

#!/bin/sh
# Compiles smoke.hlsl to the .dxil files the mod carries. Needs Microsoft's dxc (DirectXShaderCompiler) as $DXC or on
# the path. Only needed after a change to smoke.hlsl; building the mod does not need it.
set -e
cd "$(dirname "$0")"
for pass in Advect Diverge Clear Jacobi Project Carry Bricks Noise Ambient March Compose; do
    "${DXC:-dxc}" -nologo -T cs_6_0 -E "$pass" -O3 -Qstrip_debug -Qstrip_reflect -Fo "$pass.dxil" smoke.hlsl
done

/* A stand-in for AMD's amd_fidelityfx_loader_dx12.dll, for the smoke's test only (native/smoke.rs): it keeps what
   ffxDispatch is called with. x86_64-w64-mingw32-gcc -shared -o amd_fidelityfx_loader_dx12.dll stand-in-loader.c */
#include <string.h>
#define X __declspec(dllexport)
X unsigned char last[0x1B0];
X unsigned ffxCreateContext(void) { return 1; }
X unsigned ffxDestroyContext(void) { return 2; }
X unsigned ffxConfigure(void) { return 3; }
X unsigned ffxQuery(void) { return 4; }
X unsigned ffxDispatch(void **context, const void *desc) { (void)context; memcpy(last, desc, sizeof last); return 0; }

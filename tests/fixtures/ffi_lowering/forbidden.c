/* An unused executable section is still part of the pinned artifact. */
__asm__(".pushsection .text.unused,\"ax\"\n"
#ifdef __aarch64__
        ".inst 0xd51ba280\n"
#else
        ".byte 0x0f, 0x01, 0xef\n"
#endif
        ".popsection\n");

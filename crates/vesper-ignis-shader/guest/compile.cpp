// Ignis's Slang guest. One session, module and link for all requested
// targets. The WASI host supplies the source on stdin and no preopens.
#include <slang.h>
#include <slang-com-ptr.h>
#include <array>
#include <cerrno>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

#ifdef __EMSCRIPTEN__
// The upstream libraries also contain driver utilities that use POSIX.
// Deny those calls inside the guest, leaving only Preview 1 stdio imports.
extern "C" {
int __syscall_chmod(intptr_t, int) { return -EPERM; }
int __syscall_dup3(int, int, int) { return -EPERM; }
int __syscall_pipe(intptr_t) { return -EPERM; }
int __syscall_pipe2(intptr_t, int) { return -EPERM; }
int __syscall_getdents64(int, intptr_t, size_t) { return -EPERM; }
int __syscall_getcwd(intptr_t, size_t) { return -EPERM; }
int __syscall_readlinkat(int, intptr_t, intptr_t, size_t) { return -EPERM; }
int __syscall_unlinkat(int, intptr_t, int) { return -EPERM; }
int __syscall_rmdir(intptr_t) { return -EPERM; }
// The standalone module has no JS heap views to refresh.
void emscripten_notify_memory_growth(size_t) {}
}
#endif

using Slang::ComPtr;

namespace {
constexpr size_t maxSource = 1 << 20;
constexpr size_t maxEntries = 32;
constexpr size_t bitsPerByte = 8;
constexpr int modeArg = 1;
constexpr int firstEntry = 2;
constexpr int failure = 1;
constexpr char portable[] = "portable";
constexpr char vulkan[] = "vulkan";
constexpr char heap[] = "heap128";
constexpr int heapStride = 128; // Vulkan maximum buffer descriptor size
constexpr char magic[] = "IGNIS01";
constexpr char moduleName[] = "ignis";
constexpr char sourceName[] = "ignis.slang";

bool check(SlangResult result, ComPtr<slang::IBlob>& diagnostics) {
    if (diagnostics) {
        std::fwrite(diagnostics->getBufferPointer(), 1, diagnostics->getBufferSize(), stderr);
        diagnostics.setNull();
    }
    return SLANG_SUCCEEDED(result);
}

// Both wasm32 and the protocol use little endian. Use explicit octets so the
// same guest can be checked against the native Slang SDK on any build host.
bool writeBlob(slang::IBlob* blob) {
    if (!blob || !blob->getBufferSize() || blob->getBufferSize() > UINT32_MAX) return false;
    auto size = static_cast<uint32_t>(blob->getBufferSize());
    for (size_t i = 0; i < sizeof(size); ++i) {
        if (std::putc(static_cast<uint8_t>(size >> (i * bitsPerByte)), stdout) == EOF) return false;
    }
    return std::fwrite(blob->getBufferPointer(), 1, size, stdout) == size;
}

struct Output {
    SlangCompileTarget format;
    const char* profile;
};
constexpr Output outputs[] = {
    {SLANG_SPIRV, "spirv_1_6"},
    {SLANG_HLSL, "sm_6_9"},
    {SLANG_METAL, nullptr},
};
} // namespace

int main(int argc, char** argv) {
    if (argc <= firstEntry || argc - firstEntry > maxEntries) return failure;
    const bool all = !std::strcmp(argv[modeArg], portable);
    const bool useHeap = !std::strcmp(argv[modeArg], heap);
    if (!all && !useHeap && std::strcmp(argv[modeArg], vulkan)) return failure;
    std::string source(maxSource + 1, '\0');
    source.resize(std::fread(source.data(), 1, source.size(), stdin));
    if (!std::feof(stdin) || source.empty() || source.find('\0') != std::string::npos)
        return failure;

    ComPtr<slang::IGlobalSession> global;
    if (SLANG_FAILED(slang::createGlobalSession(global.writeRef()))) return failure;
    std::array<slang::TargetDesc, std::size(outputs)> targets;
    slang::SessionDesc sessionDesc{};
    sessionDesc.targets = targets.data();
    sessionDesc.targetCount = all ? targets.size() : 1;
    for (SlangInt i = 0; i < sessionDesc.targetCount; ++i) {
        targets[i].format = outputs[i].format;
        if (outputs[i].profile) {
            targets[i].profile = global->findProfile(outputs[i].profile);
            if (targets[i].profile == SLANG_PROFILE_UNKNOWN) return failure;
        }
        targets[i].forceGLSLScalarBufferLayout = true;
    }
    std::vector<slang::CompilerOptionEntry> direct = {
        {slang::CompilerOptionName::EmitSpirvDirectly, {slang::CompilerOptionValueKind::Int, 1}},
        {slang::CompilerOptionName::VulkanUseEntryPointName, {slang::CompilerOptionValueKind::Int, 1}},
    };
    if (useHeap) {
        auto capability = global->findCapability("spvDescriptorHeapEXT");
        if (capability == SLANG_CAPABILITY_UNKNOWN) return failure;
        direct.push_back({slang::CompilerOptionName::Capability,
                          {slang::CompilerOptionValueKind::Int, static_cast<int>(capability)}});
        direct.push_back({slang::CompilerOptionName::SPIRVResourceHeapStride,
                          {slang::CompilerOptionValueKind::Int, heapStride}});
    }
    targets.front().compilerOptionEntries = direct.data();
    targets.front().compilerOptionEntryCount = std::size(direct);
    ComPtr<slang::ISession> session;
    if (SLANG_FAILED(global->createSession(sessionDesc, session.writeRef()))) return failure;
    ComPtr<slang::IBlob> diagnostics;
    auto module = session->loadModuleFromSourceString(
        moduleName, sourceName, source.c_str(), diagnostics.writeRef());
    if (!check(module ? SLANG_OK : SLANG_FAIL, diagnostics)) return failure;
    std::vector<slang::IComponentType*> components{module};
    std::vector<ComPtr<slang::IEntryPoint>> entries(argc - firstEntry);
    for (size_t i = 0; i < entries.size(); ++i) {
        auto name = argv[i + firstEntry];
        if (SLANG_FAILED(module->findEntryPointByName(name, entries[i].writeRef()))) {
            std::fprintf(stderr, "no shader entry %s\n", name);
            return failure;
        }
        components.push_back(entries[i]);
    }
    ComPtr<slang::IComponentType> program, linked;
    if (!check(session->createCompositeComponentType(
            components.data(), components.size(), program.writeRef(), diagnostics.writeRef()),
            diagnostics)) return failure;
    if (!check(program->link(linked.writeRef(), diagnostics.writeRef()), diagnostics))
        return failure;
    if (std::fwrite(magic, 1, sizeof(magic), stdout) != sizeof(magic)) return failure;
    for (SlangInt i = 0; i < sessionDesc.targetCount; ++i) {
        auto layout = linked->getLayout(i, diagnostics.writeRef());
        if (!check(layout ? SLANG_OK : SLANG_FAIL, diagnostics)) return failure;
        ComPtr<slang::IBlob> reflection;
        if (SLANG_FAILED(layout->toJson(reflection.writeRef())) || !writeBlob(reflection))
            return failure;
        for (size_t entry = 0; entry < entries.size(); ++entry) {
            ComPtr<slang::IBlob> binary;
            if (!check(linked->getEntryPointCode(
                    entry, i, binary.writeRef(), diagnostics.writeRef()), diagnostics)
                || !writeBlob(binary)) return failure;
        }
    }
    return std::fflush(stdout) ? failure : 0;
}

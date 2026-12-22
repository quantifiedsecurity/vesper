# The pinned Wasmtime C API on Windows x86-64, for the scripts that build a
# Vesper program against it. Dot-source this file.

# Same release as `WASMTIME_VERSION` in tools/bazel/wasmtime.bzl.
$wasmtimeRelease = 'v51.0.1'
$wasmtimeArchiveSha256 = 'b400609c38922dc564aa1647e24f5da4937a9b78a1e93412dbfce2a0b2d2dc0d'

# Downloads the release into the directory `$Work`, copies its DLL there, where
# Windows looks for it first when the program is beside it, and answers the
# directory to link against.
function Install-WasmtimeCApi {
    param([Parameter(Mandatory)][string]$Work)

    $archiveName = "wasmtime-$wasmtimeRelease-x86_64-windows-c-api"
    $url = "https://github.com/bytecodealliance/wasmtime/releases/download/$wasmtimeRelease/$archiveName.zip"
    $archive = Join-Path $Work "$archiveName.zip"
    Invoke-WebRequest -Uri $url -OutFile $archive
    $digest = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
    if ($digest -ne $wasmtimeArchiveSha256) { throw 'Wasmtime C API archive checksum mismatch' }
    Expand-Archive -LiteralPath $archive -DestinationPath $Work
    $libraries = Join-Path $Work "$archiveName/lib"
    $link = New-Item -ItemType Directory -Path (Join-Path $Work 'link')
    # The release calls the import library of the DLL `wasmtime.dll.lib`, beside
    # a static `wasmtime.lib`; a Vesper build asks the linker for `wasmtime.lib`.
    Copy-Item -LiteralPath (Join-Path $libraries 'wasmtime.dll.lib') -Destination (Join-Path $link 'wasmtime.lib')
    Copy-Item -LiteralPath (Join-Path $libraries 'wasmtime.dll') -Destination $Work
    $link.FullName
}

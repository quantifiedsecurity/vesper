param(
    [Parameter(Mandatory)][string]$Compiler
)

# Check `@vesper/wasmtime`, `@vesper/wasi-host` and `@vesper/loom-host` against
# the Wasmtime C API on Windows x86-64, as `aspect acceptance
# test-wasmtime-bindings` does on Linux and macOS. Run it from the repository
# root. Downloads the pinned C API release, builds each package under
# `tests/wasmtime` with -Compiler against its `wasmtime.dll`, and runs it. A
# program's exit status is the number of the first check that fails. The WASI
# host's test makes symbolic links, which needs an elevated shell or Developer
# Mode.

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

# Same release as `WASMTIME_VERSION` in tools/bazel/wasmtime.bzl.
$release = 'v51.0.1'
$archiveName = "wasmtime-$release-x86_64-windows-c-api"
$url = "https://github.com/bytecodealliance/wasmtime/releases/download/$release/$archiveName.zip"
$archiveSha256 = 'b400609c38922dc564aa1647e24f5da4937a9b78a1e93412dbfce2a0b2d2dc0d'
$runtimeLibrary = 'wasmtime.dll'
# The release calls the import library of the DLL `wasmtime.dll.lib`, beside a
# static `wasmtime.lib`; a Vesper build asks the linker for `wasmtime.lib`.
$importLibrary = 'wasmtime.dll.lib'
$linkedName = 'wasmtime.lib'
$bindingsPackage = 'tests/wasmtime/components'
# These two programs are given an empty directory to build a tree in.
$treePackages = @('tests/wasmtime/wasi', 'tests/wasmtime/loom')

$compilerPath = (Resolve-Path -LiteralPath $Compiler).Path
$work = [IO.Directory]::CreateTempSubdirectory('vesper-wasmtime-c-api-')
try {
    $archive = Join-Path $work "$archiveName.zip"
    Invoke-WebRequest -Uri $url -OutFile $archive
    $digest = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
    if ($digest -ne $archiveSha256) { throw 'Wasmtime C API archive checksum mismatch' }
    Expand-Archive -LiteralPath $archive -DestinationPath $work
    $libraries = Join-Path $work "$archiveName/lib"
    $link = New-Item -ItemType Directory -Path (Join-Path $work 'link')
    Copy-Item -LiteralPath (Join-Path $libraries $importLibrary) -Destination (Join-Path $link $linkedName)
    # Beside the programs, where Windows looks for it first.
    Copy-Item -LiteralPath (Join-Path $libraries $runtimeLibrary) -Destination $work

    foreach ($package in @($bindingsPackage) + $treePackages) {
        $name = Split-Path -Leaf $package
        $program = Join-Path $work "$name.exe"
        & $compilerPath build $package -o $program --link-search $link.FullName
        if ($LASTEXITCODE -ne 0) { throw "wasmtime bindings: $package did not build" }
        $arguments = @()
        if ($package -in $treePackages) {
            $tree = New-Item -ItemType Directory -Path (Join-Path $work "$name-tree")
            $arguments = @($tree.FullName)
        }
        & $program @arguments
        if ($LASTEXITCODE -ne 0) { throw "wasmtime bindings: $package check $LASTEXITCODE failed" }
    }
    Write-Output 'wasmtime bindings: every check passed'
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}

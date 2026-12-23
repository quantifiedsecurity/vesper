param(
    [Parameter(Mandatory)][string]$Compiler
)

# Check `@vesper/wasmtime`, `@vesper/wasi-host`, `@vesper/loom-host` and
# `@vesper/nexus-wasmtime` against the Wasmtime C API on Windows x86-64, as `aspect acceptance
# test-wasmtime-bindings` does on Linux and macOS. Run it from the repository
# root. Downloads the pinned C API release, builds each package under
# `tests/wasmtime` with -Compiler against its `wasmtime.dll`, and runs it. A
# program's exit status is the number of the first check that fails. Every
# program runs, and the script fails at the end if any of them did. The WASI
# host's test makes symbolic links, which needs an elevated shell or Developer
# Mode.

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

. (Join-Path $PSScriptRoot 'wasmtime-c-api.ps1')

$bindingsPackage = 'tests/wasmtime/components'
# These two programs are given an empty directory to build a tree in.
$treePackages = @('tests/wasmtime/wasi', 'tests/wasmtime/loom')
$nexusHostPackage = 'tests/wasmtime/nexus-host'

$compilerPath = (Resolve-Path -LiteralPath $Compiler).Path
$work = [IO.Directory]::CreateTempSubdirectory('vesper-wasmtime-c-api-')
try {
    $link = Install-WasmtimeCApi -Work $work.FullName
    $failures = @()

    foreach ($package in @($bindingsPackage) + $treePackages + $nexusHostPackage) {
        $name = Split-Path -Leaf $package
        $program = Join-Path $work "$name.exe"
        & $compilerPath build $package -o $program --link-search $link
        if ($LASTEXITCODE -ne 0) {
            $failures += "$package did not build"
            continue
        }
        $arguments = @()
        if ($package -in $treePackages) {
            $tree = New-Item -ItemType Directory -Path (Join-Path $work "$name-tree")
            $arguments = @($tree.FullName)
        }
        & $program @arguments
        if ($LASTEXITCODE -ne 0) { $failures += "$package check $LASTEXITCODE failed" }
    }
    if ($failures) { throw "wasmtime bindings: $($failures -join '; ')" }
    Write-Output 'wasmtime bindings: every check passed'
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}

param(
    [Parameter(Mandatory)]
    [string]$AgilityDirectory,

    [string]$DxcDirectory,

    [string]$DirectStorageDirectory,

    [string]$DxcWasm,

    [string]$WasmtimeLibraryDirectory,

    [string]$StateObjectCompiler,

    [uint32]$AdapterIndex = 0,

    [switch]$RequireWorkGraphs,

    [string]$Compiler = $env:VESPER_NATIVE_BINARY
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

if ([bool]$DxcWasm -ne [bool]$WasmtimeLibraryDirectory) {
    throw 'Pass both -DxcWasm and -WasmtimeLibraryDirectory to run the WASI DXC acceptance.'
}
if ($DirectStorageDirectory -and !$DxcDirectory) {
    throw 'Pass -DxcDirectory with -DirectStorageDirectory to run the GPU residency checks.'
}
if ($RequireWorkGraphs -and !$DxcDirectory) {
    throw 'Pass -DxcDirectory with -RequireWorkGraphs to compile the Work Graph library.'
}
if ($StateObjectCompiler -and !$DirectStorageDirectory -and !$DxcWasm) {
    throw 'Enable DirectStorage or WASI DXC acceptance to stage shaders for the offline compiler.'
}

function Build-AcceptanceShaderDatabase {
    param(
        [string]$CompilerPath,
        [string]$ExecutablePath,
        [string]$SodbPath,
        [string]$PsdbPath,
        [uint32]$Adapter
    )

    & $CompilerPath set-identity $SodbPath --app-id '6c89d88f-e62a-4826-9099-2b863ecb47ad' --name 'Ignis Verified Shader Acceptance' --exe-filename ([IO.Path]::GetFileName($ExecutablePath)) --app-version '0x1' --engine 'Ignis' --engine-version '0x1'
    if ($LASTEXITCODE -ne 0) {
        throw "Ignis shader database identity failed with exit code $LASTEXITCODE."
    }
    & $CompilerPath compile --adapter $Adapter --single-threaded $SodbPath $PsdbPath
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $PsdbPath -PathType Leaf)) {
        throw "Ignis offline shader database compilation failed with exit code $LASTEXITCODE."
    }
}

$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
if (!$Compiler) {
    $Compiler = Join-Path $root 'target/stage2/vesper.exe'
}
$Compiler = (Resolve-Path -LiteralPath $Compiler).Path
$sdk = (Resolve-Path -LiteralPath $AgilityDirectory).Path
if ($StateObjectCompiler) {
    $StateObjectCompiler = (Resolve-Path -LiteralPath $StateObjectCompiler).Path
}
$ignis = Join-Path $root 'crates/vesper-ignis'
$vesper = Join-Path $ignis 'vesper'
$windows = (Join-Path $vesper 'windows').Replace('\', '/')
$shader = (Join-Path $vesper 'shader').Replace('\', '/')
$hash = (Join-Path $root 'packages/vesper-std/hash').Replace('\', '/')
$envPackage = (Join-Path $root 'packages/vesper-std/env').Replace('\', '/')
$build = Get-Content -Raw -LiteralPath (Join-Path $ignis 'BUILD.bazel')
$decl = [regex]::Match($build, '(?ms)^SOURCES = \[\r?\n(.*?)^\]')
if (!$decl.Success) {
    throw 'Could not read the Ignis planner source order from BUILD.bazel.'
}
$names = [regex]::Matches($decl.Groups[1].Value, '"([a-z0-9_]+\.ves)"')
if ($names.Count -eq 0) {
    throw 'The Ignis planner source list is empty.'
}

$scratchPrefix = 'vesper-ignis-lifecycle-'
$scratch = [IO.Directory]::CreateTempSubdirectory($scratchPrefix)
try {
    $sourceDir = [IO.Directory]::CreateDirectory((Join-Path $scratch.FullName 'src'))
    $source = foreach ($name in $names) {
        Get-Content -Raw -LiteralPath (Join-Path $vesper ('src/' + $name.Groups[1].Value))
    }
    $fixtures = foreach ($name in @('windows_lifecycle.ves', 'windows_compute_lifecycle.ves')) {
        Get-Content -Raw -LiteralPath (Join-Path $vesper ('tests/' + $name))
    }
    [IO.File]::WriteAllText((Join-Path $sourceDir.FullName 'lib.ves'), ($source + $fixtures -join "`n"))
    Copy-Item -LiteralPath (Join-Path $vesper 'windows-acceptance/src/compute.ves') -Destination $sourceDir.FullName
    $manifest = @(
        '[package]'
        'name = "@vesper/ignis-lifecycle-acceptance"'
        'version = "0.1.0"'
        'edition = "2026"'
        'capability_ceiling = ["Alloc", "Fail", "Ffi[IgnisWin32]", "Ffi[IgnisDxgi]", "Ffi[PulseSys]", "Ffi[StdEnv]"]'
        ''
        '[dependencies]'
        ('"@vesper/ignis-windows" = { version = "^0.1", path = "' + $windows + '" }')
        ('"@vesper/ignis-shader" = { version = "^0.1", path = "' + $shader + '" }')
        ('"@vesper-std/hash" = { version = "^0.1", path = "' + $hash + '" }')
        ('"@vesper-std/env" = { version = "^0.1", path = "' + $envPackage + '" }')
    )
    [IO.File]::WriteAllLines((Join-Path $scratch.FullName 'Loom.toml'), $manifest)
    Copy-Item -LiteralPath (Join-Path $sdk 'D3D12Core.dll') -Destination $scratch.FullName
    $arguments = @()
    if ($DxcDirectory) {
        $dxc = (Resolve-Path -LiteralPath $DxcDirectory).Path
        foreach ($dll in @('dxcompiler.dll', 'dxil.dll')) {
            Copy-Item -LiteralPath (Join-Path $dxc $dll) -Destination $scratch.FullName
        }
        $arguments = @('compute')
        if ($RequireWorkGraphs) {
            $arguments += 'require-work-graphs'
        }
    }

    $exe = Join-Path $scratch.FullName 'ignis-lifecycle-acceptance.exe'
    & $Compiler build $scratch.FullName -o $exe
    if ($LASTEXITCODE -ne 0) {
        throw "Ignis lifecycle acceptance build failed with exit code $LASTEXITCODE."
    }
    & $exe @arguments
    if ($LASTEXITCODE -ne 0) {
        throw "Ignis lifecycle acceptance failed with exit code $LASTEXITCODE."
    }
    Write-Output 'Ignis lifecycle acceptance passed.'

    if ($DirectStorageDirectory) {
        $storage = (Resolve-Path -LiteralPath $DirectStorageDirectory).Path
        foreach ($dll in @('dstorage.dll', 'dstoragecore.dll')) {
            Copy-Item -LiteralPath (Join-Path $storage $dll) -Destination $scratch.FullName
        }
        $storageExe = Join-Path $scratch.FullName 'ignis-verified-sodb-acceptance.exe'
        & $Compiler build (Join-Path $vesper 'windows-acceptance') -o $storageExe
        if ($LASTEXITCODE -ne 0) {
            throw "Ignis DirectStorage acceptance build failed with exit code $LASTEXITCODE."
        }
        $fixture = Join-Path $scratch.FullName 'gdeflate-fixture.bin'
        $storageArguments = @($fixture, './')
        if ($StateObjectCompiler) {
            $storageSodb = Join-Path $scratch.FullName 'native-shaders.sodb'
            $storageArguments += $storageSodb
        }
        & $storageExe @storageArguments
        if ($LASTEXITCODE -ne 0) {
            throw "Ignis DirectStorage acceptance failed with exit code $LASTEXITCODE."
        }
        Write-Output 'Ignis DirectStorage acceptance passed.'
        if ($StateObjectCompiler) {
            $storagePsdb = Join-Path $scratch.FullName 'native-shaders.psdb'
            Build-AcceptanceShaderDatabase $StateObjectCompiler $storageExe $storageSodb $storagePsdb $AdapterIndex
            & $storageExe @storageArguments $storagePsdb "$storagePsdb.missing"
            if ($LASTEXITCODE -ne 0) {
                throw "Ignis PSDB delivery and fallback failed with exit code $LASTEXITCODE."
            }
            Write-Output 'Ignis native compute and graphics PSDB delivery and fallback passed.'
        }
    }

    if ($DxcWasm) {
        $dxcCore = (Resolve-Path -LiteralPath $DxcWasm).Path
        $wasmtime = (Resolve-Path -LiteralPath $WasmtimeLibraryDirectory).Path
        Copy-Item -LiteralPath (Join-Path $wasmtime 'wasmtime.dll') -Destination $scratch.FullName
        # The linker resolves wasmtime.lib from the VSYS name. The Wasmtime
        # archive names its DLL import library wasmtime.dll.lib.
        Copy-Item -LiteralPath (Join-Path $wasmtime 'wasmtime.dll.lib') -Destination (Join-Path $scratch.FullName 'wasmtime.lib')
        $shaderExe = Join-Path $scratch.FullName 'ignis-wasi-dxc-acceptance.exe'
        & $Compiler build (Join-Path $vesper 'shader-acceptance') --link-search $scratch.FullName -o $shaderExe
        if ($LASTEXITCODE -ne 0) {
            throw "Ignis WASI DXC acceptance build failed with exit code $LASTEXITCODE."
        }
        $cache = [IO.Directory]::CreateDirectory((Join-Path $scratch.FullName 'shader-cache'))
        $shaderSodb = Join-Path $scratch.FullName 'wasi-shaders.sodb'
        & $shaderExe $dxcCore $cache.FullName './' $shaderSodb
        if ($LASTEXITCODE -ne 0) {
            throw "Ignis WASI DXC acceptance failed with exit code $LASTEXITCODE."
        }
        Write-Output 'Ignis WASI DXC acceptance passed.'
        if ($StateObjectCompiler) {
            $shaderPsdb = Join-Path $scratch.FullName 'wasi-shaders.psdb'
            Build-AcceptanceShaderDatabase $StateObjectCompiler $shaderExe $shaderSodb $shaderPsdb $AdapterIndex
            & $shaderExe $dxcCore $cache.FullName './' $shaderSodb $shaderPsdb "$shaderPsdb.missing"
            if ($LASTEXITCODE -ne 0) {
                throw "Ignis WASI PSDB delivery and fallback failed with exit code $LASTEXITCODE."
            }
            Write-Output 'Ignis offline PSDB compilation, WASI shader delivery, and fallback passed.'
        }
    }
} finally {
    $temp = [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath())
    if ($scratch.Parent.FullName -ne $temp -or !$scratch.Name.StartsWith($scratchPrefix)) {
        throw "Unexpected acceptance scratch path: $($scratch.FullName)"
    }
    # The shader CAS marks stored objects read-only.
    Remove-Item -LiteralPath $scratch.FullName -Recurse -Force
}

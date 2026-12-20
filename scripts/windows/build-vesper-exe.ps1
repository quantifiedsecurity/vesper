param(
    [string]$Out = 'target/windows-cli/vesper.exe',
    [string]$Package = 'packages/vesper-cli',
    [string]$Target = 'x86_64-pc-windows-msvc',
    [string]$Builder = 'target/bootstrap-stage2/exe-builder.wasm',
    [string]$WorkDir = 'target/windows-cli',
    [switch]$RebuildBuilder,
    [switch]$NoPrecompile,
    [switch]$KeepScratch
)

# Build a native Windows `vesper.exe` locally from the checkout using the
# Stage 2 exe builder (`@vesper/exe-builder`) and MSVC (`link-vesper-exe.ps1`).
# Mirrors the multi-phase protocol in `.aspect/lib/stage2_exe_builder.axl`.

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
$cwd = $PWD.ProviderPath

$wasmtimeTarget = '@wasmtime//:wasmtime'
$guestRoot = '/w'
$guestOut = '/o'
$statusFileName = 'vesper_exe.status'
$statusPrefix = 'object '
$scratchSuffix = '.stage2'
$linkSuffix = '.link'
$precompiledName = 'vesper-exe-builder.cwasm'

# `OBJECT_*` reason codes from `@vesper/exe-builder`.
$objectBuilt = 0
$objectTrapped = 4
$objectParked = 7

# Multi-phase pipeline constants.
$phaseRequest = 'request'
$phaseMain = 'main'
$phaseObject = 'object'
$phaseGenerics = 'generics'
$phaseObjectBatched = 'object-batched'
$phases = @('walk', 'inline-input', 'inline', 'inline-apply', 'hoist', 'facts', $phaseMain, $phaseObject)
$consumedSidecars = @{
    'inline'       = '.inline'
    'inline-apply' = '.words'
    'main'         = '.facts'
}
$batchSidecars = @('.instance-cursor', '.instances')
$batchProtocol = 'generic-batches-v1'
$batchesMore = 'generic-batches-more'
$batchesDone = 'generic-batches-done'
$maxBatchRuns = 1000000

# 35-bit heap reservation (32 GiB virtual address space) matching stage2_exe_builder.axl.
$reservationBytes = [int64]1 -shl 35
$profileEnv = 'VESPER_STAGE2_MEMORY_PROFILE'
$profileOn = '1'
$precompileEnv = 'VESPER_STAGE2_EXE_PRECOMPILE'
$precompileOff = '0'

# Link plan tokens.
$planLibrary = 'lib '
$planObject = 'obj '
$planModes = @('s', 'd')
$forbiddenBackend = 'cranelift'

function Stop-Build([string]$Message, [int]$Code = 1) {
    [Console]::Error.WriteLine($Message)
    exit $Code
}

function Remove-IfExists([string]$Path) {
    if ([IO.File]::Exists($Path)) {
        [IO.File]::Delete($Path)
    }
}

function Get-Wasmtime {
    if ($env:WASMTIME_BIN) { return $env:WASMTIME_BIN }
    if ($env:WASMTIME) { return $env:WASMTIME }
    $external = Join-Path $root 'bazel-bin/external'
    if ([IO.Directory]::Exists($external)) {
        $directories = @(Get-ChildItem -LiteralPath $external -Directory -Filter '+wasmtime+wasmtime_*' | Sort-Object Name)
        foreach ($name in 'wasmtime.exe', 'wasmtime') {
            foreach ($directory in $directories) {
                $candidate = Join-Path $directory.FullName $name
                if ([IO.File]::Exists($candidate)) { return $candidate }
            }
        }
    }
    $binary = Get-Command wasmtime -CommandType Application -ErrorAction SilentlyContinue
    if ($binary) { return @($binary)[0].Source }
    $bazel = Get-Command bazel -CommandType Application -ErrorAction SilentlyContinue
    if (!$bazel) { $bazel = Get-Command bazelisk -CommandType Application -ErrorAction SilentlyContinue }
    if ($bazel) {
        $command = @($bazel)[0].Source
        Push-Location -LiteralPath $root
        try {
            & $command build $wasmtimeTarget | ForEach-Object { [Console]::Error.WriteLine($_) }
            if ($LASTEXITCODE) { exit $LASTEXITCODE }
            $outputs = & $command cquery --output=files $wasmtimeTarget 2>$null
            if (!$LASTEXITCODE -and $outputs) {
                $candidate = [IO.Path]::GetFullPath(@($outputs)[0], $root)
                if ([IO.File]::Exists($candidate)) { return $candidate }
            }
        }
        finally { Pop-Location }
    }
    Stop-Build 'Could not find Wasmtime (set WASMTIME_BIN, put wasmtime on PATH, or use Bazel)'
}

function Parse-Status([string]$Text) {
    if ($null -eq $Text) { return $null }
    $newlineIdx = $Text.IndexOf("`n")
    if ($newlineIdx -ge 0) {
        $firstLine = $Text.Substring(0, $newlineIdx).TrimEnd("`r")
        $rest = $Text.Substring($newlineIdx + 1)
    } else {
        $firstLine = $Text.TrimEnd("`r")
        $rest = ''
    }
    if (!$firstLine.StartsWith($statusPrefix, [StringComparison]::Ordinal)) {
        return $null
    }
    $reasonStr = $firstLine.Substring($statusPrefix.Length)
    $reason = 0
    if (![int]::TryParse($reasonStr, [ref]$reason)) {
        return $null
    }
    return @{
        Reason = $reason
        Error  = $rest
    }
}

function Invoke-Phase([hashtable]$Job, [string]$Phase) {
    $statusPath = Join-Path $Job.Scratch $statusFileName
    Remove-IfExists $statusPath
    if ($Phase -eq $phaseRequest) {
        Remove-IfExists ($Job.Object + $linkSuffix)
        Remove-IfExists $Job.Object
    }

    $argv = [System.Collections.Generic.List[string]]::new()
    $argv.Add('run')
    foreach ($opt in $Job.Options) {
        $argv.Add($opt)
    }
    if ([Environment]::GetEnvironmentVariable($profileEnv) -eq $profileOn) {
        $argv.Add('--env')
        $argv.Add("$profileEnv=$profileOn")
    }
    $rootPosix = $Job.Root.Replace('\', '/')
    $scratchPosix = $Job.Scratch.Replace('\', '/')
    $pkgPosix = $Job.Package.Replace('\', '/').TrimStart('/')
    $argv.Add('--dir')
    $argv.Add("${rootPosix}::${guestRoot}")
    $argv.Add('--dir')
    $argv.Add("${scratchPosix}::${guestOut}")
    $argv.Add('--argv0')
    $argv.Add('exe-builder')
    $argv.Add($Job.Builder)
    $argv.Add("${guestRoot}/${pkgPosix}")
    $argv.Add($Job.Target)
    $argv.Add("${guestOut}/$($Job.Name)")
    $argv.Add("${guestOut}/${statusFileName}")
    if ($Phase) {
        $argv.Add($Phase)
    }

    Write-Host "== exe-builder phase: $Phase"
    Push-Location -LiteralPath $Job.Root
    try {
        & $Job.Runtime @argv
        $exitCode = $LASTEXITCODE
    }
    finally {
        Pop-Location
    }

    $statusText = if ([IO.File]::Exists($statusPath)) { [IO.File]::ReadAllText($statusPath) } else { $null }
    $outcome = Parse-Status $statusText
    if ($exitCode -eq 0) {
        if ($null -eq $outcome) {
            Stop-Build "${statusPath}: no usable status after phase $Phase"
        }
        return $outcome
    }
    if ($null -ne $outcome -and $outcome.Reason -eq $objectTrapped) {
        $outcome.Error = "$($Job.Runtime) failed (exit $exitCode)"
        return $outcome
    }
    Stop-Build "$($Job.Runtime) failed (exit $exitCode) in phase $Phase" $exitCode
}

function Invoke-Generics([hashtable]$Job) {
    foreach ($sidecar in $batchSidecars) {
        Remove-IfExists ($Job.Object + $sidecar)
    }
    for ($i = 0; $i -lt $maxBatchRuns; $i++) {
        $outcome = Invoke-Phase $Job $phaseGenerics
        if ($outcome.Reason -ne $objectParked) {
            return $outcome
        }
        $answer = $outcome.Error.Trim()
        if ($answer -eq $batchesDone) {
            return Invoke-Phase $Job $phaseObjectBatched
        }
        if ($answer -ne $batchesMore) {
            Stop-Build "the generics phase answered '$answer'"
        }
    }
    Stop-Build "the generics phase did not finish in $maxBatchRuns runs"
}

function Convert-GuestPlan([string]$Text) {
    $lines = [System.Collections.Generic.List[string]]::new()
    if ([string]::IsNullOrEmpty($Text)) {
        return ''
    }
    foreach ($rawLine in ($Text -split "`r?`n")) {
        if ($rawLine.Length -eq 0) { continue }
        if ($rawLine.ToLowerInvariant().Contains($forbiddenBackend)) {
            Stop-Build "SH7 link plan depends on Cranelift: $rawLine"
        }
        if ($rawLine.StartsWith($planLibrary, [StringComparison]::Ordinal)) {
            $rest = $rawLine.Substring($planLibrary.Length)
            $spaceIdx = $rest.LastIndexOf(' ')
            if ($spaceIdx -le 0) {
                Stop-Build "Malformed link plan line: $rawLine"
            }
            $mode = $rest.Substring($spaceIdx + 1)
            if ($mode -cnotin $planModes) {
                Stop-Build "Malformed link plan line: $rawLine"
            }
            $lines.Add($rawLine)
        } elseif ($rawLine.StartsWith($planObject, [StringComparison]::Ordinal)) {
            $path = $rawLine.Substring($planObject.Length)
            $prefix = "${guestRoot}/"
            if (!$path.StartsWith($prefix, [StringComparison]::Ordinal)) {
                Stop-Build "link plan object $path is not under $guestRoot"
            }
            $relative = $path.Substring($prefix.Length)
            if (($relative -split '/') -contains '..') {
                Stop-Build "link plan object escapes the tree: $path"
            }
            $lines.Add("${planObject}${relative}")
        } else {
            Stop-Build "Malformed link plan line: $rawLine"
        }
    }
    return ($lines -join "`n") + $(if ($lines.Count -gt 0) { "`n" } else { '' })
}

$builderPath = [IO.Path]::GetFullPath($Builder, $cwd)
if ($RebuildBuilder -or ![IO.File]::Exists($builderPath)) {
    Write-Host "== Building Stage 2 exe-builder: $builderPath"
    $bootstrapScript = Join-Path $PSScriptRoot 'bootstrap-stage2.ps1'
    & $bootstrapScript exe-builder-core $builderPath
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$wasmtime = Get-Wasmtime
Write-Host "== Using wasmtime: $wasmtime"

$workPath = [IO.Path]::GetFullPath($WorkDir, $cwd)
[void][IO.Directory]::CreateDirectory($workPath)

$objectPath = Join-Path $workPath 'vesper.obj'
$planPath = Join-Path $workPath 'vesper.plan'
$outPath = [IO.Path]::GetFullPath($Out, $cwd)
$scratchPath = $objectPath + $scratchSuffix

if ([IO.Directory]::Exists($scratchPath)) {
    [IO.Directory]::Delete($scratchPath, $true)
}
[void][IO.Directory]::CreateDirectory($scratchPath)

try {
    $options = @('-O', "memory-reservation=$reservationBytes")
    $activeBuilder = $builderPath
    $shouldPrecompile = !$NoPrecompile -and ([Environment]::GetEnvironmentVariable($precompileEnv) -ne $precompileOff)
    if ($shouldPrecompile) {
        $precompiledPath = Join-Path $scratchPath $precompiledName
        Write-Host "== Precompiling exe-builder -> $precompiledPath"
        $compileArgs = @('compile', '-C', 'cache=n') + $options + @('-o', $precompiledPath, $builderPath)
        & $wasmtime @compileArgs
        if ($LASTEXITCODE -eq 0 -and [IO.File]::Exists($precompiledPath)) {
            $activeBuilder = $precompiledPath
            $options = $options + @('-C', 'cache=n', '--allow-precompiled')
        } else {
            [Console]::Error.WriteLine('the exe builder was not precompiled, running it as is')
        }
    }

    $job = @{
        Runtime = $wasmtime
        Options = $options
        Builder = $activeBuilder
        Root    = $root
        Package = $Package
        Target  = $Target
        Scratch = $scratchPath
        Name    = 'vesper.obj'
        Object  = (Join-Path $scratchPath 'vesper.obj')
    }

    $outcome = Invoke-Phase $job $phaseRequest
    if ($outcome.Reason -eq $objectParked) {
        $batches = $false
        foreach ($phase in $phases) {
            if ($phase -eq $phaseObject -and $batches) {
                $outcome = Invoke-Generics $job
                break
            }
            $outcome = Invoke-Phase $job $phase
            if ($outcome.Reason -ne $objectParked) {
                break
            }
            if ($consumedSidecars.ContainsKey($phase)) {
                Remove-IfExists ($job.Object + $consumedSidecars[$phase])
            }
            if ($phase -eq $phaseMain) {
                $batches = ($outcome.Error.Trim() -eq $batchProtocol)
            }
        }
        if ($outcome.Reason -eq $objectParked) {
            Stop-Build 'the last phase parked its result'
        }
    }

    if ($outcome.Reason -ne $objectBuilt) {
        Stop-Build "the exe builder declined $Package (object reason $($outcome.Reason)): $($outcome.Error)"
    }

    $objInfo = [IO.FileInfo]::new($job.Object)
    if (!$objInfo.Exists -or $objInfo.Length -eq 0) {
        Stop-Build "the exe builder did not produce a nonempty object at $($job.Object)"
    }

    $rawPlanPath = $job.Object + $linkSuffix
    $rawPlan = if ([IO.File]::Exists($rawPlanPath)) { [IO.File]::ReadAllText($rawPlanPath) } else { '' }
    $planText = Convert-GuestPlan $rawPlan
    [IO.File]::WriteAllText($planPath, $planText)

    Remove-IfExists $objectPath
    [IO.File]::Move($job.Object, $objectPath)

    Write-Host "== Linking $outPath"
    $linkScript = Join-Path $PSScriptRoot 'link-vesper-exe.ps1'
    & $linkScript -Object $objectPath -Plan $planPath -Workspace $root -Out $outPath
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "== Built $outPath"
    & $outPath --version
}
finally {
    if (!$KeepScratch -and [IO.Directory]::Exists($scratchPath)) {
        [IO.Directory]::Delete($scratchPath, $true)
    }
}

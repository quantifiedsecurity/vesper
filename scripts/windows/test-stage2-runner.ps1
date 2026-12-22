param(
    [Parameter(Mandatory)][string]$Compiler
)

# Check the Stage 2 runner (`packages/vesper-stage2-runner`) on Windows x86-64,
# as `aspect acceptance test-stage2-runner --seed-build` does on Linux and
# macOS. Run it from the repository root. Builds the runner with -Compiler
# against the pinned Wasmtime C API, runs the cases of
# `tests/wasmtime/stage2-runner/cases.json`, and builds the corpus with the
# committed Stage 2 seed on the runner.

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

. (Join-Path $PSScriptRoot 'wasmtime-c-api.ps1')

$package = 'packages/vesper-stage2-runner'
$fixtures = 'tests/wasmtime/stage2-runner'
$seed = 'bootstrap/stage2-seed/stage2.wasm'
# A run that takes longer than this has hung.
$hangMilliseconds = 60000
$corpus = 'fibonacci.ves', 'counter.ves', 'closures.ves', 'fail.ves'
# The fewest corpus programs that must build. The rest may decline.
$minimumBuilt = 1
$manifest = "[package]`nname = `"probe`"`nversion = `"0.1.0`"`n"

function Invoke-Runner {
    param([string]$Program, [string[]]$Arguments, [string]$Directory)

    $start = [Diagnostics.ProcessStartInfo]::new($Program)
    foreach ($argument in $Arguments) { $start.ArgumentList.Add($argument) }
    $start.WorkingDirectory = $Directory
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $process = [Diagnostics.Process]::Start($start)
    $output = $process.StandardOutput.ReadToEndAsync()
    $errors = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit($hangMilliseconds)) {
        $process.Kill()
        throw "stage2 runner: hung on $Arguments"
    }
    $process.WaitForExit()
    [pscustomobject]@{ Status = $process.ExitCode; Output = $output.Result; Errors = $errors.Result }
}

$root = (Get-Location).Path
$compilerPath = (Resolve-Path -LiteralPath $Compiler).Path
$work = [IO.Directory]::CreateTempSubdirectory('vesper-stage2-runner-')
try {
    $link = Install-WasmtimeCApi -Work $work.FullName
    $program = Join-Path $work 'vesper-stage2-runner.exe'
    & $compilerPath build $package -o $program --link-search $link
    if ($LASTEXITCODE -ne 0) { throw 'stage2 runner: did not build' }

    $directory = Join-Path $root $fixtures
    $cases = Get-Content -Raw -LiteralPath (Join-Path $directory 'cases.json') | ConvertFrom-Json
    foreach ($case in $cases) {
        $result = Invoke-Runner -Program $program -Arguments $case.args -Directory $directory
        $passed = $result.Status -eq $case.status
        foreach ($text in $case.stderr) {
            if (-not $result.Errors.Contains($text)) { $passed = $false }
        }
        if ($case.or_stderr -and $result.Errors.Contains($case.or_stderr)) { $passed = $true }
        if (-not $passed) { throw "stage2 runner: $($case.what): exit $($result.Status)`n$($result.Errors)" }
    }

    & git lfs pull --include $seed
    if ($LASTEXITCODE -ne 0) { throw 'stage2 runner: git lfs pull failed' }
    $built = 0
    foreach ($example in $corpus) {
        $out = Join-Path $work $example
        $source = New-Item -ItemType Directory -Path (Join-Path $out 'pkg/src')
        Copy-Item -LiteralPath (Join-Path $root "examples/$example") -Destination (Join-Path $source 'main.ves')
        Set-Content -LiteralPath (Join-Path $out 'pkg/Loom.toml') -Value $manifest -NoNewline
        $arguments = '--dir', "$root=.", '--dir', "$out=/out", (Join-Path $root $seed), '/out/pkg', '/out/out.wasm', 'main'
        $result = Invoke-Runner -Program $program -Arguments $arguments -Directory $root
        if ($result.Status -ne 0) { throw "stage2 runner: $example`: exit $($result.Status)`n$($result.Errors)" }
        if (Test-Path -LiteralPath (Join-Path $out 'out.wasm')) {
            $built++
        } elseif (-not (Test-Path -LiteralPath (Join-Path $out 'out.wasm.err.txt'))) {
            throw "stage2 runner: $example`: neither a module nor an error text"
        }
    }
    if ($built -lt $minimumBuilt) { throw "stage2 runner: only $built corpus programs built" }
    Write-Output 'stage2 runner: every check passed'
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}

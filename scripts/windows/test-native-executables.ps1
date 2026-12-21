$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

$toolRoot = Resolve-Path (Join-Path $PSScriptRoot '../..')
$root = if ($env:PLATFORM_WORKSPACE) { Resolve-Path -LiteralPath $env:PLATFORM_WORKSPACE } else { $toolRoot }
$previousBuildUi = $env:VESPER_BUILD_UI
Push-Location $root
try {
    $env:VESPER_BUILD_UI = 'simple'
    if (!$env:VESPER_NATIVE_BINARY) {
        throw 'Set VESPER_NATIVE_BINARY to the compiler executable.'
    }
    $compiler = (Resolve-Path -LiteralPath $env:VESPER_NATIVE_BINARY).Path
    $casesPath = 'scripts/native-example-cases.txt'
    if (!(Test-Path -LiteralPath $casesPath -PathType Leaf)) {
        $casesPath = Join-Path $toolRoot $casesPath
    }
    $cases = @(Get-Content -LiteralPath $casesPath | Where-Object { $_ })
    if (!$cases.Count) {
        throw 'No native example cases.'
    }
    $artifacts = [IO.Directory]::CreateTempSubdirectory('vesper-native-')
    try {
        # Every case runs, so one refusal does not hide the others.
        $failures = @()
        # Run Fibonacci through both backends with the same expected exit.
        $verified = @($cases | Where-Object { $_ -like 'fibonacci:*' } | ForEach-Object { "verified $_" })
        # Historical platform checkouts may predate the values fixture.
        $values = 'tests/cli/windows-verified/values.ves'
        $verifiedSources = @{ 'verified fibonacci' = 'examples/fibonacci.ves' }
        if (Test-Path -LiteralPath $values -PathType Leaf) {
            $verifiedSources['verified values'] = $values
            $verified += 'verified values:42'
        }
        foreach ($case in ($cases + $verified)) {
            $name, $expected = $case -split ':', 2
            $output = Join-Path $artifacts.FullName "$name${env:VESPER_NATIVE_SUFFIX}"
            $isVerified = $verifiedSources.ContainsKey($name)
            if ($isVerified) {
                & $compiler build $verifiedSources[$name] -o $output --codegen verified --target x86_64-pc-windows-msvc
            } else {
                & $compiler build "examples/$name.ves" -o $output
            }
            if ($LASTEXITCODE -ne 0) {
                $failures += "${name}: build failed with exit code $LASTEXITCODE"
                continue
            }
            if ($isVerified -and (Test-Path -LiteralPath "$output.vesper.obj")) {
                $failures += "${name}: intermediate object left behind"
                continue
            }
            & $output
            if ($LASTEXITCODE -ne [int]$expected) {
                $failures += "${name}: expected $expected, got $LASTEXITCODE"
                continue
            }
            Write-Output "${name}: host exit $expected"
        }
        if ($failures) {
            $failures | ForEach-Object { [Console]::Error.WriteLine($_) }
            throw "$($failures.Count) of $($cases.Count + $verified.Count) native example cases failed"
        }
    } finally {
        $artifacts.Delete($true)
    }
} finally {
    $env:VESPER_BUILD_UI = $previousBuildUi
    Pop-Location
}
exit 0

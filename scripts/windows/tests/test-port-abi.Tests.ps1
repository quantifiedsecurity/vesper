BeforeAll {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')
    $script:Script = Get-ScriptUnderTest 'test-port-abi.ps1'
    $script:ToolRoot = (Resolve-Path (Join-Path $WindowsScripts '../..')).Path
    $script:Variables = @(
        'PLATFORM_WORKSPACE', 'VESPER_PORT_HARNESS_SHARD', 'VESPER_PORT_COMPILER',
        'CARGO_TARGET_DIR', 'VESPER_PORT_HARNESS_CRATES'
    )

    # A workspace holding the given plan, or none when $Plan is null.
    function New-Workspace($Plan) {
        $workspace = Join-Path $TestDrive ([guid]::NewGuid())
        [void][IO.Directory]::CreateDirectory((Join-Path $workspace 'scripts'))
        if ($null -ne $Plan) {
            $json = ConvertTo-Json -InputObject @($Plan) -Depth 5
            [IO.File]::WriteAllText((Join-Path $workspace 'scripts/port-abi-plan.json'), $json)
        }
        return $workspace
    }

    function New-Compiler([string]$Workspace, [string]$Target = 'target') {
        $directory = Join-Path $Workspace "$Target/debug"
        [void][IO.Directory]::CreateDirectory($directory)
        $compiler = Join-Path $directory 'vesper.exe'
        [IO.File]::WriteAllText($compiler, '')
        return $compiler
    }

    # Cargo prints $Fake.Log and exits with $Fake.Status for its arguments,
    # joined by spaces, and notes the compiler each run was given.
    function Add-Cargo {
        $Fake.Log = @{}
        $Fake.Status = @{}
        $Fake.Compilers = [Collections.Generic.List[string]]::new()
        Add-FakeTool cargo {
            param($Arguments)
            $key = $Arguments -join ' '
            $Fake.Compilers.Add($env:VESPER_PORT_COMPILER)
            $status = $Fake.Status[$key]
            if ($status) {
                $global:LASTEXITCODE = $status
            }
            if ($Fake.Log.Contains($key)) {
                $Fake.Log[$key]
            }
        }
    }

    function Get-CargoArgument {
        return @(Get-FakeCall cargo | ForEach-Object { $_.Arguments -join ' ' })
    }

    $script:Divergent = [ordered]@{
        args = @('-p', 'pilot', '--features', 'divergent')
        description = 'pilot port'
        failed = @('bytes', '')
        passed = @('', 'gcd')
        diagnostic = 'leaked memory'
    }
    $script:DivergentKey = 'test --locked -p pilot --features divergent'
}

Describe 'test-port-abi.ps1' {
    BeforeEach {
        Reset-FakeTool
        $script:Saved = Clear-TestEnvironment $script:Variables
        Add-Cargo
    }

    AfterEach {
        Restore-Environment $script:Saved
        Reset-FakeTool
    }

    It 'takes no shard' {
        $env:PLATFORM_WORKSPACE = New-Workspace @()
        $env:VESPER_PORT_HARNESS_SHARD = '1'
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeExactly 'The export ABI tier takes no shard.'
        Get-CargoArgument | Should -BeNullOrEmpty
    }

    It 'builds the compiler and runs every check of the plan' {
        $workspace = New-Workspace @(
            @{ crates = @('pilot'); checks = @(@{ args = @('-p', 'pilot') }, $script:Divergent) }
            @{ crates = @('build'); checks = @(@{ args = @('-p', 'build', '--', '--quiet') }) }
        )
        $env:PLATFORM_WORKSPACE = $workspace
        $compiler = New-Compiler $workspace
        $Fake.Status[$script:DivergentKey] = 101
        $Fake.Log[$script:DivergentKey] = @('test bytes ... FAILED', 'test gcd ... ok', 'error: leaked memory')
        $Fake.Log['test --locked -p pilot'] = 'pilot tests pass'
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure | Should -BeNullOrEmpty
        $result.ExitCode | Should -Be 0
        Get-CargoArgument | Should -Be @(
            'build --locked --bin vesper',
            'test --locked -p pilot',
            $script:DivergentKey,
            'test --locked -p build -- --quiet'
        )
        (Get-FakeCall cargo)[0].Location | Should -Be $workspace
        $Fake.Compilers | Should -Be @('', $compiler, $compiler, $compiler)
        $result.Output | Should -Be @(
            'pilot tests pass',
            'Detected divergent pilot port',
            'export ABI tier done; ports run on Linux'
        )
    }

    It 'finds the compiler in CARGO_TARGET_DIR' {
        $workspace = New-Workspace @(@{ crates = @('pilot'); checks = @(@{ args = @('-p', 'pilot') }) })
        $env:PLATFORM_WORKSPACE = $workspace
        $env:CARGO_TARGET_DIR = 'out'
        $compiler = New-Compiler $workspace 'out'
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure | Should -BeNullOrEmpty
        $Fake.Compilers[1] | Should -Be $compiler
    }

    It 'uses the given compiler without building one' {
        $env:PLATFORM_WORKSPACE = New-Workspace @(@{ crates = @('pilot'); checks = @(@{ args = @('-p', 'pilot') }) })
        $env:VESPER_PORT_COMPILER = 'given'
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure | Should -BeNullOrEmpty
        Get-CargoArgument | Should -Be @('test --locked -p pilot')
    }

    It 'stops with the status of a failed build' {
        $env:PLATFORM_WORKSPACE = New-Workspace @(@{ crates = @('pilot'); checks = @(@{ args = @('-p', 'pilot') }) })
        $Fake.Status['build --locked --bin vesper'] = 101
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure | Should -BeNullOrEmpty
        $result.ExitCode | Should -Be 101
        Get-CargoArgument | Should -Be @('build --locked --bin vesper')
    }

    It 'stops when the build leaves no compiler' {
        $env:PLATFORM_WORKSPACE = New-Workspace @(@{ crates = @('pilot'); checks = @(@{ args = @('-p', 'pilot') }) })
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeLike '*Cannot find path*'
        $result.Output | Should -BeNullOrEmpty
    }

    It 'stops with the status of a failed check' {
        $env:PLATFORM_WORKSPACE = New-Workspace @(@{ crates = @('pilot'); checks = @(@{ args = @('-p', 'pilot') }, @{ args = @('-p', 'other') }) })
        $env:VESPER_PORT_COMPILER = 'given'
        $Fake.Status['test --locked -p pilot'] = 3
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure | Should -BeNullOrEmpty
        $result.ExitCode | Should -Be 3
        Get-CargoArgument | Should -Be @('test --locked -p pilot')
    }

    It 'needs no diagnostic for a divergence check' {
        $check = @{ args = @('-p', 'pilot'); description = 'pilot port'; failed = @('bytes') }
        $env:PLATFORM_WORKSPACE = New-Workspace @(@{ crates = @('pilot'); checks = @($check) })
        $env:VESPER_PORT_COMPILER = 'given'
        $Fake.Status['test --locked -p pilot'] = 101
        $Fake.Log['test --locked -p pilot'] = 'test bytes ... FAILED'
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure | Should -BeNullOrEmpty
        $result.Output | Should -Be @('Detected divergent pilot port', 'export ABI tier done; ports run on Linux')
    }

    It 'fails a divergence check that passes, and prints its log' {
        $env:PLATFORM_WORKSPACE = New-Workspace @(@{ crates = @('pilot'); checks = @($script:Divergent) })
        $env:VESPER_PORT_COMPILER = 'given'
        $Fake.Log[$script:DivergentKey] = @('test bytes ... FAILED', 'test gcd ... ok', 'error: leaked memory')
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeExactly 'Divergence check did not fail as expected: pilot port'
        $result.Output | Should -Be @("test bytes ... FAILED`ntest gcd ... ok`nerror: leaked memory")
    }

    It 'fails a divergence check whose log lacks <Missing>' -ForEach @(
        @{ Missing = 'the failed test'; Log = @('test gcd ... ok', 'leaked memory') }
        @{ Missing = 'the passed test'; Log = @('test bytes ... FAILED', 'leaked memory') }
        @{ Missing = 'the diagnostic'; Log = @('test bytes ... FAILED', 'test gcd ... ok') }
        @{ Missing = 'the exact failed line'; Log = @('test bytes ... ok', 'test gcd ... ok', 'leaked memory') }
    ) {
        $env:PLATFORM_WORKSPACE = New-Workspace @(@{ crates = @('pilot'); checks = @($script:Divergent) })
        $env:VESPER_PORT_COMPILER = 'given'
        $Fake.Status[$script:DivergentKey] = 101
        $Fake.Log[$script:DivergentKey] = $Log
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeExactly 'Divergence check did not fail as expected: pilot port'
        $result.Output | Should -Be @($Log -join "`n")
    }

    It 'runs <Expected> for the crates <Crates>' -ForEach @(
        @{ Crates = "beta  gamma`tdelta"; Expected = @('alpha', 'delta') }
        @{ Crates = 'Gamma'; Expected = @('Gamma') }
        @{ Crates = 'nothing'; Expected = @() }
        @{ Crates = 'beta all'; Expected = @('alpha', 'Gamma', 'delta', 'all') }
        @{ Crates = 'ALL'; Expected = @('alpha', 'Gamma', 'delta', 'all') }
        @{ Crates = ''; Expected = @('alpha', 'Gamma', 'delta', 'all') }
    ) {
        $env:PLATFORM_WORKSPACE = New-Workspace @(
            @{ crates = @('alpha', 'beta'); checks = @(@{ args = @('-p', 'alpha') }) }
            @{ crates = @('Gamma'); checks = @(@{ args = @('-p', 'Gamma') }) }
            @{ crates = @('delta'); checks = @(@{ args = @('-p', 'delta') }) }
            @{ crates = @('all'); checks = @(@{ args = @('-p', 'all') }) }
        )
        $env:VESPER_PORT_COMPILER = 'given'
        $env:VESPER_PORT_HARNESS_CRATES = $Crates
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure | Should -BeNullOrEmpty
        Get-CargoArgument | Should -Be @($Expected | ForEach-Object { "test --locked -p $_" })
    }

    It 'reads the plan beside the script when the workspace has none' {
        $env:PLATFORM_WORKSPACE = New-Workspace $null
        $env:VESPER_PORT_COMPILER = 'given'
        $plan = Get-Content -Raw -LiteralPath (Join-Path $script:ToolRoot 'scripts/port-abi-plan.json') | ConvertFrom-Json
        $env:VESPER_PORT_HARNESS_CRATES = $plan[0].crates[0]
        $result = Invoke-ScriptUnderTest $script:Script
        (Get-CargoArgument)[0] | Should -BeExactly ((@('test', '--locked') + $plan[0].checks[0].args) -join ' ')
        $result.Failure.Message | Should -BeLike 'Divergence check did not fail as expected: *'
    }

    It 'works in the checkout the script sits in without a platform workspace' {
        $Fake.Status['build --locked --bin vesper'] = 1
        $result = Invoke-ScriptUnderTest $script:Script
        $result.ExitCode | Should -Be 1
        (Get-FakeCall cargo)[0].Location | Should -Be $script:ToolRoot
    }

    It 'leaves a failing cargo to its exit status' {
        $env:PLATFORM_WORKSPACE = New-Workspace @()
        Reset-FakeTool
        $bin = Join-Path $TestDrive 'bin'
        $null = New-FailingExecutable $bin 'cargo'
        $path = $env:PATH
        try {
            $env:PATH = $bin + [IO.Path]::PathSeparator + $path
            $result = Invoke-ScriptUnderTest $script:Script
        } finally {
            $env:PATH = $path
        }
        $result.Failure | Should -BeNullOrEmpty
        $result.ExitCode | Should -Not -Be 0
    }
}

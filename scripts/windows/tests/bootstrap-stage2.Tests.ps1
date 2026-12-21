BeforeAll {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')
    $script:Script = Get-ScriptUnderTest 'bootstrap-stage2.ps1'
    $script:RootKey = Join-Path $WindowsScripts '../..'
    $script:Root = [IO.Path]::GetFullPath($script:RootKey)
    $script:Pinned = 'wasmtime 51.0.1 (2b8a1d7b0 2025-01-20)'
    $script:Usage = 'usage: bootstrap-stage2.ps1 <which|precompile|run|core|exe-builder-core|verify> ...'
    $script:Variables = @('WASMTIME_BIN', 'WASMTIME', 'VESPER_ALLOW_UNPINNED_WASMTIME', 'VESPER_STAGE2_SYMS')

    # Wasmtime answers --version with $Fake.Version and exits with
    # $Fake.VersionExit; compile writes "<source> compiled" unless
    # $Fake.CompileExit is set; run answers for the output file it is asked
    # for from $Fake.Runs[name], a table of Exit, Output (bytes, or none to
    # write nothing), Err and Stage, and otherwise writes $Fake.Component.
    function Add-Wasmtime([string]$Name = 'wasmtime-under-test') {
        $Fake.Version = @($script:Pinned)
        $Fake.VersionExit = 0
        $Fake.CompileExit = 0
        $Fake.Runs = @{}
        $Fake.Component = [Text.Encoding]::UTF8.GetBytes('component')
        Add-FakeTool $Name {
            param($Arguments)
            switch ($Arguments[0]) {
                '--version' {
                    $global:LASTEXITCODE = $Fake.VersionExit
                    $Fake.Version
                }
                'compile' {
                    if ($Fake.CompileExit) {
                        $global:LASTEXITCODE = $Fake.CompileExit
                        return
                    }
                    [IO.File]::WriteAllText([IO.Path]::GetFullPath($Arguments[3], (Get-Location).ProviderPath), "$($Arguments[1]) compiled")
                }
                'run' {
                    $out = [array]::LastIndexOf($Arguments, '--dir') + 1
                    $directory = $Arguments[$out] -replace '::/out$', ''
                    $name = $Arguments[-2] -replace '^/out/', ''
                    $path = [IO.Path]::Combine($directory, $name)
                    if (![IO.Directory]::Exists($directory)) { return }
                    $run = $Fake.Runs[$name]
                    if (!$run) {
                        $run = @{ Output = $Fake.Component }
                    }
                    if ($null -ne $run.Output) { [IO.File]::WriteAllBytes($path, [byte[]]$run.Output) }
                    if ($null -ne $run.Err) { [IO.File]::WriteAllText($path + '.err.txt', $run.Err) }
                    if ($null -ne $run.Stage) { [IO.File]::WriteAllText($path + '.stage', $run.Stage) }
                    if ($run.Exit) { $global:LASTEXITCODE = $run.Exit }
                }
            }
        }
        return $Name
    }

    # Get-Command answers from $Fake.Commands; Join-Path, from $Fake.Paths
    # where a joined path has an entry, so a test can move the checkout and
    # its bazel-bin/external.
    function Add-Machine {
        $Fake.Commands = @{}
        $Fake.Paths = @{ (Join-Path $script:Root 'bazel-bin/external') = (Join-Path $script:Here 'no-bazel-bin') }
        Add-FakeTool Get-Command { param($Arguments) $Fake.Commands[$Arguments[0]] }
        Add-FakeTool Join-Path {
            param($Arguments)
            $joined = Microsoft.PowerShell.Management\Join-Path $Arguments[0] $Arguments[1]
            if ($Fake.Paths.Contains($joined)) { $Fake.Paths[$joined] } else { $joined }
        }
    }

    # Moves the default work directory, which is under the checkout, into this
    # test's own directory, so a run never touches real bootstrap outputs.
    function Set-DefaultWork {
        $work = Join-Path $script:Here 'default-work'
        $Fake.Paths[(Join-Path $script:Root 'target/bootstrap-stage2')] = $work
        return $work
    }

    function Invoke-Stage2Script([string[]]$Arguments) {
        return Invoke-ScriptUnderTest $script:Script -Arguments $Arguments
    }

    function Get-RunCall {
        return @(Get-FakeCall 'wasmtime-under-test' | Where-Object { $_.Arguments[0] -ceq 'run' })
    }

    function Get-RunArgument {
        param(
            [string]$Source, [string]$Package, [string]$Output, [string]$Entry = 'main',
            [switch]$Precompiled, [string]$Symbols, [string[]]$Options = @(), [string]$Root = $script:Root
        )
        $full = [IO.Path]::GetFullPath($Output, $script:Here)
        $directory = [IO.Path]::GetDirectoryName($full)
        $expected = @('run')
        if ($Precompiled) { $expected += '--allow-precompiled' }
        $expected += $Options
        # The script gives Wasmtime forward slashes, which only matters on Windows.
        $expected += @('--dir', ($Root.Replace('\', '/') + '::.'), '--dir', ($directory.Replace('\', '/') + '::/out'))
        if ($Symbols) { $expected += @('--env', "VESPER_STAGE2_SYMS=$Symbols") }
        return $expected + @('--argv0', 'stage2', $Source, $Package, ('/out/' + [IO.Path]::GetFileName($full)), $Entry)
    }

    function New-TestFile([string]$Path, [string]$Text = 'stale') {
        $full = Join-Path $script:Here $Path
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent $full))
        [IO.File]::WriteAllText($full, $Text)
        return $full
    }
}

Describe 'bootstrap-stage2.ps1' {
    BeforeEach {
        Reset-FakeTool
        $script:Saved = Clear-TestEnvironment $script:Variables
        # TestDrive lasts for a whole Context, so each test works in a directory of its own.
        $script:Here = Join-Path $TestDrive ([guid]::NewGuid())
        [void][IO.Directory]::CreateDirectory($script:Here)
        Push-Location -LiteralPath $script:Here
        Add-Machine
        $env:WASMTIME_BIN = Add-Wasmtime
    }

    AfterEach {
        Pop-Location
        Restore-Environment $script:Saved
        Reset-FakeTool
    }

    Context 'arguments' {
        It 'shows its usage for <Arguments>' -ForEach @(
            @{ Arguments = @() }
            @{ Arguments = @('bogus') }
            @{ Arguments = @('which', 'extra') }
            @{ Arguments = @('precompile') }
            @{ Arguments = @('precompile', 'a', 'b', 'c') }
            @{ Arguments = @('run', 'a', 'b') }
            @{ Arguments = @('run', 'a', 'b', 'c', 'd', 'e') }
            @{ Arguments = @('core', 'a') }
            @{ Arguments = @('core', 'a', 'b', 'c', 'd') }
            @{ Arguments = @('exe-builder-core') }
            @{ Arguments = @('exe-builder-core', 'a', 'b', 'c') }
            @{ Arguments = @('verify') }
            @{ Arguments = @('verify', 'a', 'b', 'c') }
            @{ Arguments = @('fixed-point') }
            @{ Arguments = @('fixed-point', 'a', 'b', 'c') }
            @{ Arguments = @('run', '--precompiled', 'a', 'b') }
        ) {
            $result = Invoke-Stage2Script $Arguments
            $result.ExitCode | Should -Be 2
            $result.Errors | Should -BeExactly ($script:Usage + [Environment]::NewLine)
            $result.Output | Should -BeNullOrEmpty
            Get-FakeCall 'wasmtime-under-test' | Should -BeNullOrEmpty
        }

        It 'rejects the option <Option> for <Mode>' -ForEach @(
            @{ Mode = 'run'; Option = '--precompile' }
            @{ Mode = 'run'; Option = '-x' }
            @{ Mode = 'verify'; Option = '--precompiled' }
            @{ Mode = 'verify'; Option = '--' }
            @{ Mode = 'fixed-point'; Option = '--keep' }
        ) {
            $result = Invoke-Stage2Script @($Mode, $Option, 'a', 'b', 'c')
            $result.ExitCode | Should -Be 2
            $result.Errors | Should -BeExactly ("unknown option: $Option" + [Environment]::NewLine)
        }

        It 'takes what follows -- as values for run' {
            $result = Invoke-Stage2Script @('run', '--', '--odd', 'pkg', 'out/odd.wasm')
            $result.ExitCode | Should -Be 0
            (Get-RunCall)[0].Arguments | Should -Be (Get-RunArgument '--odd' 'pkg' 'out/odd.wasm')
        }

        It 'takes options in any case and stops at the first value' {
            $result = Invoke-Stage2Script @('run', '--PRECOMPILED', 'src.cwasm', '--precompiled', 'out/a.wasm')
            $result.ExitCode | Should -Be 0
            (Get-RunCall)[0].Arguments | Should -Be (Get-RunArgument 'src.cwasm' '--precompiled' 'out/a.wasm' -Precompiled)
        }
    }

    Context 'finding Wasmtime' {
        BeforeEach {
            $env:WASMTIME_BIN = $null
        }

        It 'takes <Expected> from <Source>' -ForEach @(
            @{ Source = 'WASMTIME_BIN before WASMTIME'; Bin = 'first'; Plain = 'second'; Path = @(); Expected = 'first' }
            @{ Source = 'WASMTIME'; Bin = $null; Plain = 'second'; Path = @(); Expected = 'second' }
            @{ Source = 'the first wasmtime on PATH'; Bin = $null; Plain = $null; Path = @('wasmtime-under-test', 'other'); Expected = 'wasmtime-under-test' }
        ) {
            if ($Bin) { $env:WASMTIME_BIN = Add-Wasmtime $Bin }
            if ($Plain) { $env:WASMTIME = Add-Wasmtime $Plain }
            $Fake.Commands.wasmtime = @($Path | ForEach-Object { [pscustomobject]@{ Source = $_ } })
            $result = Invoke-Stage2Script @('which')
            $result.ExitCode | Should -Be 0
            $result.Output | Should -Be @($Expected)
            if ($Path) {
                (Get-FakeCall Get-Command).Arguments | Should -Be @('wasmtime', '-CommandType', 'Application', '-ErrorAction', 'SilentlyContinue')
            } else {
                Get-FakeCall Get-Command | Should -BeNullOrEmpty
            }
        }

        It 'builds Wasmtime with <Tool>' -ForEach @(
            @{ Tool = 'bazel' }
            @{ Tool = 'bazelisk' }
        ) {
            $wasmtime = New-TestFile 'bazel-out/wasmtime-under-test'
            $null = Add-Wasmtime $wasmtime
            $Fake.Wasmtime = [IO.Path]::GetRelativePath($script:Root, $wasmtime)
            $Fake.Commands[$Tool] = @([pscustomobject]@{ Source = 'bazel-under-test' }, [pscustomobject]@{ Source = 'other' })
            Add-FakeTool 'bazel-under-test' {
                param($Arguments)
                if ($Arguments[0] -ceq 'build') {
                    'INFO: Build completed'
                } else {
                    $Fake.Wasmtime
                    'second-output'
                }
            }
            $result = Invoke-Stage2Script @('which')
            $result.ExitCode | Should -Be 0
            $result.Output | Should -Be @($wasmtime)
            $result.Errors | Should -BeExactly ('INFO: Build completed' + [Environment]::NewLine)
            $bazel = Get-FakeCall 'bazel-under-test'
            $bazel | ForEach-Object { $_.Arguments -join ' ' } | Should -Be @('build @wasmtime//:wasmtime', 'cquery --output=files @wasmtime//:wasmtime')
            $bazel[0].Location | Should -Be $script:Root
            (Get-FakeCall $wasmtime).Location | Should -Be $script:Here
            $lookups = @(Get-FakeCall Get-Command | ForEach-Object { $_.Arguments[0] })
            if ($Tool -ceq 'bazel') {
                $lookups | Should -Be @('wasmtime', 'bazel')
            } else {
                $lookups | Should -Be @('wasmtime', 'bazel', 'bazelisk')
            }
        }

        It 'stops when the Bazel build fails' {
            $Fake.Commands.bazel = @([pscustomobject]@{ Source = 'bazel-under-test' })
            Add-FakeTool 'bazel-under-test' -ExitCode 3
            $result = Invoke-Stage2Script @('which')
            $result.ExitCode | Should -Be 3
            @(Get-FakeCall 'bazel-under-test').Count | Should -Be 1
        }

        It 'looks in bazel-bin when Bazel <Case>' -ForEach @(
            @{ Case = 'cannot say where Wasmtime is'; Exit = 1; Output = @('decoy') }
            @{ Case = 'names nothing'; Exit = 0; Output = @() }
            @{ Case = 'names a missing file'; Exit = 0; Output = @('missing') }
        ) {
            $Fake.Commands.bazel = @([pscustomobject]@{ Source = 'bazel-under-test' })
            $Fake.CqueryExit = $Exit
            $Fake.Cquery = @($Output | ForEach-Object { if ($_ -ceq 'decoy') { New-TestFile 'decoy/wasmtime' } else { $_ } })
            Add-FakeTool 'bazel-under-test' {
                param($Arguments)
                if ($Arguments[0] -ceq 'cquery') {
                    $global:LASTEXITCODE = $Fake.CqueryExit
                    $Fake.Cquery
                }
            }
            $external = Join-Path $script:Here 'bazel-bin/external'
            $Fake.Paths[(Join-Path $script:Root 'bazel-bin/external')] = $external
            $wasmtime = New-TestFile 'bazel-bin/external/+wasmtime+wasmtime_x/wasmtime'
            $null = Add-Wasmtime $wasmtime
            $result = Invoke-Stage2Script @('which')
            $result.ExitCode | Should -Be 0
            $result.Output | Should -Be @($wasmtime)
        }

        It 'prefers wasmtime.exe, then the first directory by name, in bazel-bin' {
            $Fake.Paths[(Join-Path $script:Root 'bazel-bin/external')] = Join-Path $script:Here 'external'
            $null = New-TestFile 'external/+wasmtime+wasmtime_a/wasmtime'
            $null = New-TestFile 'external/+wasmtime+wasmtime_c/wasmtime.exe'
            $null = New-TestFile 'external/+wasmtime+wasmtime_b/wasmtime.exe'
            $null = New-TestFile 'external/!other/wasmtime.exe'
            $null = New-TestFile 'external/other/wasmtime.exe'
            $expected = Add-Wasmtime (Join-Path $script:Here 'external/+wasmtime+wasmtime_b/wasmtime.exe')
            $result = Invoke-Stage2Script @('which')
            $result.ExitCode | Should -Be 0
            $result.Output | Should -Be @($expected)
        }

        It 'ignores other directories in bazel-bin' {
            $Fake.Paths[(Join-Path $script:Root 'bazel-bin/external')] = Join-Path $script:Here 'external'
            $null = New-TestFile 'external/other/wasmtime.exe'
            $null = New-TestFile 'external/+wasmtime+wasmtime_a/wasmtime.txt'
            $result = Invoke-Stage2Script @('which')
            $result.ExitCode | Should -Be 1
        }

        It 'stops when it finds no Wasmtime' {
            $result = Invoke-Stage2Script @('which')
            $result.ExitCode | Should -Be 1
            $result.Errors | Should -BeExactly ('Could not find Wasmtime (set WASMTIME_BIN, put wasmtime on PATH, or use Bazel)' + [Environment]::NewLine)
            $result.Output | Should -BeNullOrEmpty
        }
    }

    Context 'the pinned version' {
        It 'prints the pinned Wasmtime' {
            $Fake.Version = @('wasmtime 51.0.1', 'second line')
            $result = Invoke-Stage2Script @('which')
            $result.ExitCode | Should -Be 0
            $result.Output | Should -Be @('wasmtime-under-test')
            (Get-FakeCall 'wasmtime-under-test').Arguments | Should -Be @('--version')
        }

        It 'checks the version before <Mode> does anything' -ForEach @(
            @{ Mode = 'which'; Arguments = @('which') }
            @{ Mode = 'precompile'; Arguments = @('precompile', 'stage2.wasm') }
            @{ Mode = 'core'; Arguments = @('core', 'packages/demo', 'out/demo.wasm', 'work') }
            @{ Mode = 'exe-builder-core'; Arguments = @('exe-builder-core', 'out/builder.wasm', 'work') }
            @{ Mode = 'verify'; Arguments = @('verify', 'stage2.wasm', 'work') }
        ) {
            $Fake.VersionExit = 5
            $result = Invoke-Stage2Script $Arguments
            $result.ExitCode | Should -Be 5
            $result.Output | Should -BeNullOrEmpty
            (Get-FakeCall 'wasmtime-under-test').Arguments | Should -Be @('--version')
            Test-Path -LiteralPath (Join-Path $script:Here 'work') | Should -BeFalse
        }

        It 'refuses <Reported>' -ForEach @(
            @{ Reported = 'wasmtime 50.0.0' }
            @{ Reported = 'wasmtime' }
            @{ Reported = '' }
            @{ Reported = 'wasmtime-cli 51.0.1.1' }
        ) {
            $Fake.Version = @($Reported)
            $env:VESPER_ALLOW_UNPINNED_WASMTIME = '0'
            $result = Invoke-Stage2Script @('which')
            $result.ExitCode | Should -Be 1
            $result.Errors | Should -BeExactly ("Expected wasmtime 51.0.1, got: $Reported (set VESPER_ALLOW_UNPINNED_WASMTIME=1 to override)" + [Environment]::NewLine)
        }

        It 'takes another version with VESPER_ALLOW_UNPINNED_WASMTIME=1' {
            $Fake.Version = @('wasmtime')
            $env:VESPER_ALLOW_UNPINNED_WASMTIME = '1'
            $result = Invoke-Stage2Script @('which')
            $result.ExitCode | Should -Be 0
        }

        It 'leaves a failing Wasmtime to its exit status' {
            # The stand-in answers --version and fails the run, as it takes
            # `run` for a script file it cannot find.
            $env:WASMTIME_BIN = New-FailingExecutable (Join-Path $script:Here 'bin') 'wasmtime'
            $env:VESPER_ALLOW_UNPINNED_WASMTIME = '1'
            $result = Invoke-Stage2Script @('run', 'stage2.wasm', 'packages/demo', 'demo.wasm')
            $result.Failure | Should -BeNullOrEmpty
            $result.ExitCode | Should -Not -Be 0
            $result.Errors | Should -BeExactly ("$env:WASMTIME_BIN failed" + [Environment]::NewLine)
        }

        It 'takes the pinned version alone' {
            $Fake.Version = @('wasmtime 51.0.1')
            $result = Invoke-Stage2Script @('which')
            $result.ExitCode | Should -Be 0
        }

        It 'stops at an error a command reports' {
            $env:WASMTIME_BIN = $null
            $Fake.Fail = Join-Path $script:Root 'bazel-bin/external'
            Add-FakeTool Join-Path {
                param($Arguments)
                $joined = Microsoft.PowerShell.Management\Join-Path $Arguments[0] $Arguments[1]
                if ($joined -ceq $Fake.Fail) { Write-Error 'Join-Path failed' } else { $joined }
            }
            $result = Invoke-Stage2Script @('which')
            $result.Failure.Message | Should -BeLike '*Join-Path failed*'
            $result.Errors | Should -BeNullOrEmpty
        }
    }

    Context 'precompile' {
        It 'compiles <Source> to <Output>' -ForEach @(
            @{ Source = 'stage/stage2.wasm'; Arguments = @(); Output = 'stage/stage2.cwasm' }
            @{ Source = 'stage/stage2.WASM'; Arguments = @(); Output = 'stage/stage2.WASM.cwasm' }
            @{ Source = 'stage/a.wasm.bin'; Arguments = @(); Output = 'stage/a.wasm.bin.cwasm' }
            @{ Source = 'stage/stage2.wasm'; Arguments = @('new/dir/out.cwasm'); Output = 'new/dir/out.cwasm' }
        ) {
            $stale = New-TestFile $Output
            $result = Invoke-Stage2Script (@('precompile', $Source) + $Arguments)
            $result.ExitCode | Should -Be 0
            $result.Output | Should -Be @($Output)
            (Get-FakeCall 'wasmtime-under-test')[1].Arguments | Should -Be @('compile', $Source, '-o', $Output)
            [IO.File]::ReadAllText($stale) | Should -BeExactly "$Source compiled"
        }

        It 'takes no options, so a source may start with a dash' {
            $result = Invoke-Stage2Script @('precompile', '-x.wasm')
            $result.ExitCode | Should -Be 0
            $result.Output | Should -Be @('-x.cwasm')
        }

        It 'removes the old output before compiling' {
            $stale = New-TestFile 'out/stage2.cwasm'
            $Fake.CompileExit = 4
            $result = Invoke-Stage2Script @('precompile', 'stage2.wasm', 'out/stage2.cwasm')
            $result.ExitCode | Should -Be 4
            $result.Output | Should -BeNullOrEmpty
            Test-Path -LiteralPath $stale | Should -BeFalse
        }

        It 'creates the output directory' {
            $result = Invoke-Stage2Script @('precompile', 'stage2.wasm', 'deep/new/stage2.cwasm')
            $result.ExitCode | Should -Be 0
            Test-Path -LiteralPath (Join-Path $script:Here 'deep/new/stage2.cwasm') | Should -BeTrue
        }
    }

    Context 'run' {
        It 'runs a stage with entry <Entry>' -ForEach @(
            @{ Arguments = @(); Entry = 'main' }
            @{ Arguments = @(''); Entry = 'main' }
            @{ Arguments = @('start'); Entry = 'start' }
        ) {
            $result = Invoke-Stage2Script (@('run', 'stage2.wasm', 'packages/demo', 'out/demo.wasm') + $Arguments)
            $result.ExitCode | Should -Be 0
            $result.Output | Should -BeNullOrEmpty
            $result.Errors | Should -BeNullOrEmpty
            (Get-FakeCall 'wasmtime-under-test').Arguments | Should -Be (Get-RunArgument 'stage2.wasm' 'packages/demo' 'out/demo.wasm' $Entry)
        }

        It 'runs precompiled with symbols' {
            $env:VESPER_STAGE2_SYMS = 'out/syms'
            $result = Invoke-Stage2Script @('run', '--precompiled', 'stage2.cwasm', 'packages/demo', 'demo.wasm')
            $result.ExitCode | Should -Be 0
            (Get-RunCall)[0].Arguments | Should -Be (Get-RunArgument 'stage2.cwasm' 'packages/demo' 'demo.wasm' -Precompiled -Symbols 'out/syms')
        }

        It 'removes what an earlier run left' {
            $stale = @('', '.err.txt', '.stage', '.syms') | ForEach-Object { New-TestFile "out/demo.wasm$_" }
            $result = Invoke-Stage2Script @('run', 'stage2.wasm', 'packages/demo', 'out/demo.wasm')
            $result.ExitCode | Should -Be 0
            [IO.File]::ReadAllText($stale[0]) | Should -BeExactly 'component'
            $stale | Select-Object -Skip 1 | ForEach-Object { Test-Path -LiteralPath $_ | Should -BeFalse }
        }

        It 'stops with the status of a failed run' {
            $Fake.Runs['demo.wasm'] = @{ Exit = 7; Output = [byte[]]@(1) }
            $result = Invoke-Stage2Script @('run', 'stage2.wasm', 'packages/demo', 'demo.wasm')
            $result.ExitCode | Should -Be 7
            $result.Errors | Should -BeExactly ('wasmtime-under-test failed' + [Environment]::NewLine)
        }

        It 'stops at a diagnostic' {
            $Fake.Runs['demo.wasm'] = @{ Output = [byte[]]@(1); Err = 'error: bad' }
            $result = Invoke-Stage2Script @('run', 'stage2.wasm', 'packages/demo', 'out/demo.wasm')
            $result.ExitCode | Should -Be 1
            $full = Join-Path $script:Here 'out/demo.wasm.err.txt'
            $result.Errors | Should -BeExactly ('error: bad' + [Environment]::NewLine + "Stage 2 reported a diagnostic at $full" + [Environment]::NewLine)
        }

        It 'takes an empty diagnostic file as no diagnostic' {
            $Fake.Runs['demo.wasm'] = @{ Output = [byte[]]@(1); Err = '' }
            $result = Invoke-Stage2Script @('run', 'stage2.wasm', 'packages/demo', 'out/demo.wasm')
            $result.ExitCode | Should -Be 0
        }

        It 'needs an output component when the run <Case>' -ForEach @(
            @{ Case = 'writes none'; Run = @{ Stage = 'parsed' }; Log = 'stage log:' + [Environment]::NewLine + 'parsed' + [Environment]::NewLine }
            @{ Case = 'writes an empty one'; Run = @{ Output = [byte[]]@() }; Log = '' }
        ) {
            $Fake.Runs['demo.wasm'] = $Run
            $result = Invoke-Stage2Script @('run', 'stage2.wasm', 'packages/demo', 'out/demo.wasm')
            $result.ExitCode | Should -Be 1
            $full = Join-Path $script:Here 'out/demo.wasm'
            $result.Errors | Should -BeExactly ($Log + "stage2 produced no output component at $full" + [Environment]::NewLine)
        }

        It 'gives Wasmtime forward slashes for directories' {
            $checkout = [IO.Path]::Combine($script:Here, 'check\out')
            [void][IO.Directory]::CreateDirectory($checkout)
            $Fake.Paths[$script:RootKey] = $checkout
            $result = Invoke-Stage2Script @('run', 'stage2.wasm', 'packages/demo', 'back\slash/demo.wasm')
            # Off Windows back\slash is its own directory, so the component is not found where Wasmtime wrote it;
            # on Windows both spellings name one directory and the run succeeds.
            $expectedExit = if ($IsWindows) { 0 } else { 1 }
            $result.ExitCode | Should -Be $expectedExit
            $arguments = (Get-RunCall)[0].Arguments
            $arguments[2] | Should -BeExactly ((Join-Path $script:Here 'check/out').Replace('\', '/') + '::.')
            $arguments[4] | Should -BeExactly ((Join-Path $script:Here 'back/slash').Replace('\', '/') + '::/out')
        }
    }

    Context 'core and exe-builder-core' {
        It 'builds stage A from the seed, and the core module with it' {
            $work = Set-DefaultWork
            $result = Invoke-Stage2Script @('core', 'packages/demo', 'out/demo.wasm')
            $result.ExitCode | Should -Be 0
            $result.Output | Should -Be @((Join-Path $script:Here 'out/demo.wasm'))
            $stageA = Join-Path $work 'stage2_a.wasm'
            $runs = Get-RunCall
            $runs.Count | Should -Be 2
            $runs[0].Arguments | Should -Be (Get-RunArgument (Join-Path $script:Root 'bootstrap/stage2-seed/stage2.wasm') 'packages/vesper-stage2' $stageA)
            $runs[1].Arguments | Should -Be (Get-RunArgument $stageA 'packages/demo' 'out/demo.wasm' -Options @('--env', 'VESPER_STAGE2_CORE=1'))
        }

        It 'uses the given work directory and symbols for core' {
            $env:VESPER_STAGE2_SYMS = 'syms'
            $result = Invoke-Stage2Script @('core', 'packages/demo', 'out/demo.wasm', 'work')
            $result.ExitCode | Should -Be 0
            $stageA = Join-Path $script:Here 'work/stage2_a.wasm'
            (Get-RunCall)[0].Arguments | Should -Be (Get-RunArgument (Join-Path $script:Root 'bootstrap/stage2-seed/stage2.wasm') 'packages/vesper-stage2' $stageA -Symbols 'syms')
            (Get-RunCall)[1].Arguments | Should -Be (Get-RunArgument $stageA 'packages/demo' 'out/demo.wasm' -Symbols 'syms' -Options @('--env', 'VESPER_STAGE2_CORE=1'))
        }

        It 'stops core when stage A fails' {
            $Fake.Runs['stage2_a.wasm'] = @{ Exit = 6 }
            $result = Invoke-Stage2Script @('core', 'packages/demo', 'out/demo.wasm', 'work')
            $result.ExitCode | Should -Be 6
            (Get-RunCall).Count | Should -Be 1
        }

        It 'reserves the wide heap for stages A and B and the exe builder' {
            $result = Invoke-Stage2Script @('exe-builder-core', 'out/builder.wasm', 'work')
            $result.ExitCode | Should -Be 0
            $result.Output | Should -Be @((Join-Path $script:Here 'out/builder.wasm'))
            $stageA = Join-Path $script:Here 'work/stage2_a.wasm'
            $stageB = Join-Path $script:Here 'work/stage2_b.wasm'
            $reservationBytes = 16GB
            $wide = @('--env', 'VESPER_STAGE2_HEAP_PAGES=262144', '-O', "memory-reservation=$reservationBytes")
            $runs = Get-RunCall
            $runs.Count | Should -Be 3
            $runs[0].Arguments | Should -Be (Get-RunArgument (Join-Path $script:Root 'bootstrap/stage2-seed/stage2.wasm') 'packages/vesper-stage2' $stageA -Options $wide)
            $runs[1].Arguments | Should -Be (Get-RunArgument $stageA 'packages/vesper-stage2' $stageB -Options $wide)
            $runs[2].Arguments | Should -Be (Get-RunArgument $stageB 'packages/vesper-exe-builder' 'out/builder.wasm' -Options $wide)
        }

        It 'uses the default work directory for the exe builder' {
            $work = Set-DefaultWork
            $result = Invoke-Stage2Script @('exe-builder-core', 'out/builder.wasm')
            $result.ExitCode | Should -Be 0
            (Get-RunCall)[1].Arguments[-4] | Should -BeExactly (Join-Path $work 'stage2_a.wasm')
        }
    }

    Context 'verify' {
        BeforeEach {
            $script:Original = New-TestFile 'stage2.wasm' 'the seed'
            $Fake.Runs['stage3.wasm'] = @{ Output = [IO.File]::ReadAllBytes($script:Original) }
        }

        It 'verifies the fixed point with <Mode>' -ForEach @(
            @{ Mode = 'verify' }
            @{ Mode = 'fixed-point' }
        ) {
            $result = Invoke-Stage2Script @($Mode, 'stage2.wasm', 'work')
            $result.ExitCode | Should -Be 0
            $result.Output | Should -Be @(
                "== Using $script:Pinned (wasmtime-under-test)",
                '== Stage 2 fixed-point verified under wasmtime: stage2 == stage3 (8 bytes)'
            )
            $stage3 = Join-Path $script:Here 'work/stage3.wasm'
            (Get-RunCall)[0].Arguments | Should -Be (Get-RunArgument 'stage2.wasm' 'packages/vesper-stage2' $stage3 -Symbols '1')
            Get-FakeCall 'wasmtime-under-test' | Where-Object { $_.Arguments[0] -ceq 'compile' } | Should -BeNullOrEmpty
        }

        It 'joins a several-line version' {
            $Fake.Version = @('wasmtime 51.0.1', 'second')
            $result = Invoke-Stage2Script @('verify', 'stage2.wasm', 'work')
            $result.Output[0] | Should -BeExactly "== Using wasmtime 51.0.1`nsecond (wasmtime-under-test)"
        }

        It 'verifies a precompiled stage with the given symbols' {
            $env:VESPER_STAGE2_SYMS = 'syms'
            $result = Invoke-Stage2Script @('verify', '--precompile', 'stage2.wasm', 'work')
            $result.ExitCode | Should -Be 0
            $cwasm = Join-Path $script:Here 'work/stage2.cwasm'
            $calls = Get-FakeCall 'wasmtime-under-test'
            $calls[1].Arguments | Should -Be @('compile', 'stage2.wasm', '-o', $cwasm)
            $calls[2].Arguments | Should -Be (Get-RunArgument $cwasm 'packages/vesper-stage2' (Join-Path $script:Here 'work/stage3.wasm') -Precompiled -Symbols 'syms')
        }

        It 'uses the default work directory' {
            $work = Set-DefaultWork
            $result = Invoke-Stage2Script @('verify', 'stage2.wasm')
            $result.ExitCode | Should -Be 0
            (Get-RunCall)[0].Arguments[-2] | Should -BeExactly '/out/stage3.wasm'
            (Get-RunCall)[0].Arguments[4] | Should -BeExactly ($work.Replace('\', '/') + '::/out')
        }

        It 'stops at a mismatch' {
            $Fake.Runs['stage3.wasm'] = @{ Output = [Text.Encoding]::UTF8.GetBytes('the seeD') }
            $result = Invoke-Stage2Script @('verify', 'stage2.wasm', 'work')
            $result.ExitCode | Should -Be 1
            $stage3 = Join-Path $script:Here 'work/stage3.wasm'
            $result.Errors | Should -BeExactly ("stage2 fixed-point mismatch: stage2.wasm differs from $stage3" + [Environment]::NewLine)
            $result.Output | Should -Be @("== Using $script:Pinned (wasmtime-under-test)")
        }
    }
}

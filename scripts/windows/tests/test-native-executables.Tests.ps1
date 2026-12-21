BeforeAll {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')
    $script:Script = Get-ScriptUnderTest 'test-native-executables.ps1'
    $script:ToolRoot = (Resolve-Path (Join-Path $WindowsScripts '../..')).Path
    $script:Variables = @('PLATFORM_WORKSPACE', 'VESPER_NATIVE_BINARY', 'VESPER_NATIVE_SUFFIX', 'VESPER_BUILD_UI')

    # A workspace holding the given case list, or none when $Cases is null.
    function New-Workspace($Cases) {
        $workspace = Join-Path $TestDrive ([guid]::NewGuid())
        [void][IO.Directory]::CreateDirectory((Join-Path $workspace 'scripts'))
        if ($null -ne $Cases) {
            [IO.File]::WriteAllText((Join-Path $workspace 'scripts/native-example-cases.txt'), $Cases)
        }
        return $workspace
    }

    # A compiler that fails with $Fake.BuildExit[name] or builds the example
    # into the fake tool "program:<name>", which a test adds with its exit code.
    function Add-Compiler {
        $compiler = Join-Path $TestDrive 'vesper'
        [IO.File]::WriteAllText($compiler, '')
        $env:VESPER_NATIVE_BINARY = $compiler
        $Fake.BuildExit = @{}
        $Fake.BuildUi = @()
        Add-FakeTool $compiler {
            param($Arguments)
            $Fake.BuildUi += $env:VESPER_BUILD_UI
            $name = [IO.Path]::GetFileNameWithoutExtension($Arguments[1])
            $status = $Fake.BuildExit[$name]
            if ($status) {
                $global:LASTEXITCODE = $status
                return
            }
            [IO.File]::WriteAllText($Arguments[3], '')
            if ($Fake.LeaveObject -and $Arguments -contains '--codegen') {
                [IO.File]::WriteAllText("$($Arguments[3]).vesper.obj", '')
            }
            Add-FakeAlias $Arguments[3] "program:$name"
        }
        return $compiler
    }
}

Describe 'test-native-executables.ps1' {
    BeforeEach {
        Reset-FakeTool
        $script:Saved = Clear-TestEnvironment $script:Variables
        $env:VESPER_BUILD_UI = 'fancy'
    }

    AfterEach {
        Restore-Environment $script:Saved
        Reset-FakeTool
    }

    It 'builds and runs every case in the platform workspace' {
        $workspace = New-Workspace "hello:0`n`nanswer:42`n"
        $env:PLATFORM_WORKSPACE = $workspace
        $env:VESPER_NATIVE_SUFFIX = '.exe'
        $compiler = Add-Compiler
        Add-FakeTool 'program:hello'
        Add-FakeTool 'program:answer' -ExitCode 42
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure | Should -BeNullOrEmpty
        $result.ExitCode | Should -Be 0
        $result.Output | Should -Be @('hello: host exit 0', 'answer: host exit 42')
        $result.Errors | Should -BeNullOrEmpty
        $builds = Get-FakeCall $compiler
        $builds.Count | Should -Be 2
        $artifacts = Split-Path -Parent $builds[0].Arguments[3]
        Split-Path -Leaf $artifacts | Should -BeLike 'vesper-native-*'
        $builds[0].Arguments | Should -Be @('build', 'examples/hello.ves', '-o', (Join-Path $artifacts 'hello.exe'))
        $builds[1].Arguments | Should -Be @('build', 'examples/answer.ves', '-o', (Join-Path $artifacts 'answer.exe'))
        $builds[0].Location | Should -Be $workspace
        $Fake.BuildUi | Should -Be @('simple', 'simple')
        $env:VESPER_BUILD_UI | Should -Be 'fancy'
        Test-Path -LiteralPath $artifacts | Should -BeFalse
        (Get-FakeCall 'program:answer').Count | Should -Be 1
    }

    It 'builds Fibonacci with both backends and checks the configured exit code' {
        $env:PLATFORM_WORKSPACE = New-Workspace "fibonacci:13`n"
        $env:VESPER_NATIVE_SUFFIX = '.exe'
        $compiler = Add-Compiler
        Add-FakeTool 'program:fibonacci' -ExitCode 13
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure | Should -BeNullOrEmpty
        $result.Output | Should -Be @('fibonacci: host exit 13', 'verified fibonacci: host exit 13')
        $builds = Get-FakeCall $compiler
        $builds.Count | Should -Be 2
        $artifacts = Split-Path -Parent $builds[0].Arguments[3]
        $builds[1].Arguments | Should -BeExactly @('build', 'examples/fibonacci.ves', '-o', (Join-Path $artifacts 'verified fibonacci.exe'), '--codegen', 'verified', '--target', 'x86_64-pc-windows-msvc')
        (Get-FakeCall 'program:fibonacci').Count | Should -Be 2
        Test-Path -LiteralPath $artifacts | Should -BeFalse
    }

    It 'runs the verified enum, floating-point and string fixture when present' {
        $workspace = New-Workspace "hello:0`n"
        $env:PLATFORM_WORKSPACE = $workspace
        $env:VESPER_NATIVE_SUFFIX = '.exe'
        $source = 'tests/cli/windows-verified/values.ves'
        $fixture = Join-Path $workspace $source
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent $fixture))
        [IO.File]::WriteAllText($fixture, '')
        $compiler = Add-Compiler
        Add-FakeTool 'program:hello'
        Add-FakeTool 'program:values' -ExitCode 42
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure | Should -BeNullOrEmpty
        $result.Output | Should -Be @('hello: host exit 0', 'verified values: host exit 42')
        $builds = Get-FakeCall $compiler
        $builds.Count | Should -Be 2
        $artifacts = Split-Path -Parent $builds[0].Arguments[3]
        $builds[1].Arguments | Should -BeExactly @('build', $source, '-o', (Join-Path $artifacts 'verified values.exe'), '--codegen', 'verified', '--target', 'x86_64-pc-windows-msvc')
        Test-Path -LiteralPath $artifacts | Should -BeFalse
    }

    It 'counts a leaked verified object once and skips running that output' {
        $env:PLATFORM_WORKSPACE = New-Workspace "fibonacci:55`n"
        $compiler = Add-Compiler
        $Fake.LeaveObject = $true
        Add-FakeTool 'program:fibonacci' -ExitCode 55
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeExactly '1 of 2 native example cases failed'
        $result.Errors | Should -BeExactly ("verified fibonacci: intermediate object left behind" + [Environment]::NewLine)
        (Get-FakeCall 'program:fibonacci').Count | Should -Be 1
        Test-Path -LiteralPath (Split-Path -Parent (Get-FakeCall $compiler)[0].Arguments[3]) | Should -BeFalse
    }

    It 'reports every failed case and fails once all have run' {
        $env:PLATFORM_WORKSPACE = New-Workspace "broken:0`nwrong:42`nhello:0`n"
        $compiler = Add-Compiler
        $Fake.BuildExit.broken = 1
        Add-FakeTool 'program:wrong' -ExitCode 41
        Add-FakeTool 'program:hello'
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeExactly '2 of 3 native example cases failed'
        $result.Errors | Should -BeExactly ("broken: build failed with exit code 1" + [Environment]::NewLine + "wrong: expected 42, got 41" + [Environment]::NewLine)
        $result.Output | Should -Be @('hello: host exit 0')
        (Get-FakeCall $compiler).Count | Should -Be 3
        $env:VESPER_BUILD_UI | Should -Be 'fancy'
    }

    It 'reports a case that <Case>' -ForEach @(
        @{ Case = 'exits with its expected status'; Line = 'hello:7'; Build = 0; Exit = 7; Output = @('hello: host exit 7'); Errors = $null }
        @{ Case = 'fails to build'; Line = 'hello:0'; Build = 3; Exit = 0; Output = @(); Errors = 'hello: build failed with exit code 3' }
        @{ Case = 'exits with another status'; Line = 'hello:7'; Build = 0; Exit = 6; Output = @(); Errors = 'hello: expected 7, got 6' }
        @{ Case = 'exits with zero for a nonzero status'; Line = 'hello:7'; Build = 0; Exit = 0; Output = @(); Errors = 'hello: expected 7, got 0' }
    ) {
        $env:PLATFORM_WORKSPACE = New-Workspace "$Line`n"
        $null = Add-Compiler
        $Fake.BuildExit.hello = $Build
        Add-FakeTool 'program:hello' -ExitCode $Exit
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Output | Should -Be $Output
        if ($Errors) {
            $result.Errors | Should -BeExactly ($Errors + [Environment]::NewLine)
            $result.Failure.Message | Should -BeExactly '1 of 1 native example cases failed'
        } else {
            $result.Errors | Should -BeNullOrEmpty
            $result.Failure | Should -BeNullOrEmpty
        }
    }

    It 'reads the cases beside the script when the workspace has none' {
        $env:PLATFORM_WORKSPACE = New-Workspace $null
        $cases = @(Get-Content -LiteralPath (Join-Path $script:ToolRoot 'scripts/native-example-cases.txt') | Where-Object { $_ })
        $verified = @($cases | Where-Object { $_ -like 'fibonacci:*' })
        $total = $cases.Count + $verified.Count
        $compiler = Add-Compiler
        foreach ($case in $cases) { $Fake.BuildExit[($case -split ':')[0]] = 1 }
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeExactly "$total of $total native example cases failed"
        $calls = @(Get-FakeCall $compiler)
        $calls.Count | Should -Be $total
        $calls[0].Arguments[1] | Should -BeExactly ('examples/' + ($cases[0] -split ':')[0] + '.ves')
        if ($verified.Count -gt 0) {
            $calls[-1].Arguments[1] | Should -BeExactly 'examples/fibonacci.ves'
            $calls[-1].Arguments | Should -Contain '--codegen'
            $calls[-1].Arguments | Should -Contain 'verified'
        }
    }

    It 'works in the checkout the script sits in without a platform workspace' {
        $compiler = Add-Compiler
        $result = Invoke-ScriptUnderTest $script:Script
        $first = Get-FakeCall $compiler | Select-Object -First 1
        $first.Location | Should -Be $script:ToolRoot
        $result.Failure | Should -Not -BeNullOrEmpty
    }

    It 'needs at least one case in <Case>' -ForEach @(
        @{ Case = 'an empty list'; Cases = '' }
        @{ Case = 'a list of blank lines'; Cases = "`n`n" }
    ) {
        $env:PLATFORM_WORKSPACE = New-Workspace $Cases
        $compiler = Add-Compiler
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeExactly 'No native example cases.'
        Get-FakeCall $compiler | Should -BeNullOrEmpty
    }

    It 'needs VESPER_NATIVE_BINARY' {
        $env:PLATFORM_WORKSPACE = New-Workspace "hello:0`n"
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeExactly 'Set VESPER_NATIVE_BINARY to the compiler executable.'
        $env:VESPER_BUILD_UI | Should -Be 'fancy'
    }

    It 'stops at the first error a command reports' {
        $env:PLATFORM_WORKSPACE = New-Workspace "hello:0`n"
        $env:VESPER_NATIVE_BINARY = Join-Path $TestDrive 'missing-vesper'
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeLike '*Cannot find path*'
    }

    It 'takes everything after the first colon as the expected status' {
        $env:PLATFORM_WORKSPACE = New-Workspace "hello:4:2`n"
        $null = Add-Compiler
        Add-FakeTool 'program:hello' -ExitCode 4
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeLike '*"4:2"*'
    }

    It 'records a compiler that exits nonzero as a failed case' {
        $env:PLATFORM_WORKSPACE = New-Workspace "hello:0`n"
        $env:VESPER_NATIVE_BINARY = New-FailingExecutable (Join-Path $TestDrive 'bin') 'vesper'
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeExactly '1 of 1 native example cases failed'
        $result.Errors | Should -BeLike 'hello: build failed with exit code *'
    }
}

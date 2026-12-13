BeforeAll {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')
    $script:Script = Get-ScriptUnderTest 'test-vesperw.ps1'
    $script:Root = (Resolve-Path (Join-Path $WindowsScripts '../..')).Path
    $script:GuiSubsystem = 2
    $script:ConsoleSubsystem = 3

    # The fewest bytes Get-PeSubsystem reads: the PE header's offset at 0x3c,
    # and the Subsystem field 4 + 20 + 68 bytes past the header.
    function global:New-PeFile([string]$Path, [int]$Subsystem) {
        $header = 0x80
        $field = $header + 4 + 20 + 68
        $bytes = [byte[]]::new($field + 4)
        [BitConverter]::GetBytes([int32]$header).CopyTo($bytes, 0x3c)
        [BitConverter]::GetBytes([uint16]$Subsystem).CopyTo($bytes, $field)
        [IO.File]::WriteAllBytes($Path, $bytes)
    }

    function global:Get-ArgumentValue([string[]]$Arguments, [string]$Name) {
        return $Arguments[[array]::IndexOf($Arguments, $Name) + 1]
    }

    # A compiler that exits with $Fake.BuildExit and writes a launcher of
    # subsystem $Fake.LauncherSubsystem, and a Start-Process that answers
    # each run from $Fake.Runs, by program file name and arguments.
    function Add-Compiler([int]$Subsystem = $script:ConsoleSubsystem) {
        $compiler = Join-Path $TestDrive 'built-vesper.exe'
        New-PeFile $compiler $Subsystem
        $Fake.BuildExit = 0
        $Fake.LauncherSubsystem = $script:GuiSubsystem
        $Fake.Runs = @{
            'vesper.exe --version' = @{ Code = 0; Output = "vesper 1.0`n"; Errors = '' }
            'vesperw.exe --version' = @{ Code = 0; Output = "vesper 1.0`n"; Errors = '' }
            'vesper.exe no-such-command' = @{ Code = 2; Output = ''; Errors = "unknown command`n" }
            'vesperw.exe no-such-command' = @{ Code = 2; Output = ''; Errors = "unknown command`n" }
        }
        $Fake.Started = [Collections.Generic.List[object]]::new()
        Add-FakeTool $compiler {
            param($Arguments)
            if ($Fake.BuildExit) {
                $global:LASTEXITCODE = $Fake.BuildExit
                return
            }
            New-PeFile $Arguments[3] $Fake.LauncherSubsystem
        }
        Add-FakeTool Start-Process {
            param($Arguments)
            $program = Get-ArgumentValue $Arguments '-FilePath'
            $Fake.Work = Split-Path -Parent $program
            $Fake.Started.Add([pscustomobject]@{
                    Arguments = $Arguments
                    Program = $program
                    Present = Test-Path -LiteralPath $program -PathType Leaf
                })
            $run = $Fake.Runs["$(Split-Path -Leaf $program) $(Get-ArgumentValue $Arguments '-ArgumentList')"]
            [IO.File]::WriteAllText((Get-ArgumentValue $Arguments '-RedirectStandardOutput'), $run.Output)
            [IO.File]::WriteAllText((Get-ArgumentValue $Arguments '-RedirectStandardError'), $run.Errors)
            [pscustomobject]@{ ExitCode = $run.Code }
        }
        return $compiler
    }
}

Describe 'test-vesperw.ps1' {
    BeforeEach {
        Reset-FakeTool
    }

    AfterEach {
        Reset-FakeTool
    }

    It 'builds a GUI launcher that answers as the compiler does' {
        $compiler = Add-Compiler
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ Vesper = $compiler }
        $result.Failure | Should -BeNullOrEmpty
        $result.ExitCode | Should -Be 0
        $result.Output | Should -Be @(
            'vesperw.exe --version : exit 0, same output as vesper.exe',
            'vesperw.exe no-such-command : exit 2, same output as vesper.exe'
        )
        $work = $Fake.Work
        Split-Path -Leaf $work | Should -BeLike 'vesper-vesperw-*'
        $launcher = Join-Path $work 'vesperw.exe'
        (Get-FakeCall $compiler).Arguments | Should -Be @(
            'build', (($script:Root -replace '\\', '/') + '/packages/vesper-vesperw'), '-o', $launcher
        )
        $Fake.Started.Program | Should -Be @(
            (Join-Path $work 'vesper.exe'), $launcher, (Join-Path $work 'vesper.exe'), $launcher
        )
        $Fake.Started.Present | Should -Be @($true, $true, $true, $true)
        $Fake.Started[0].Arguments | Should -Be @(
            '-FilePath', (Join-Path $work 'vesper.exe'), '-ArgumentList', '--version', '-Wait', '-PassThru',
            '-WindowStyle', 'Hidden',
            '-RedirectStandardOutput', (Join-Path $work 'stdout.txt'),
            '-RedirectStandardError', (Join-Path $work 'stderr.txt')
        )
        Test-Path -LiteralPath $work | Should -BeFalse
    }

    It 'passes the package path with forward slashes' {
        $compiler = Add-Compiler
        Add-FakeTool Resolve-Path {
            param($Arguments)
            if ('-LiteralPath' -cin $Arguments) {
                Microsoft.PowerShell.Management\Resolve-Path -LiteralPath $Arguments[1]
            } else {
                [pscustomobject]@{ Path = 'C:\checkout\vesper' }
            }
        }
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ Vesper = $compiler }
        $result.Failure | Should -BeNullOrEmpty
        (Get-FakeCall $compiler).Arguments[1] | Should -BeExactly 'C:/checkout/vesper/packages/vesper-vesperw'
    }

    It 'copies the compiler beside the launcher' {
        $compiler = Add-Compiler
        Add-FakeTool Start-Process {
            param($Arguments)
            $Fake.Copied = [IO.File]::ReadAllBytes($Arguments[1])
            throw 'stop here'
        }
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ Vesper = $compiler }
        $result.Failure.Message | Should -BeLike '*stop here*'
        $Fake.Copied | Should -Be ([IO.File]::ReadAllBytes($compiler))
    }

    It 'ignores what the two programs write to standard error' {
        $compiler = Add-Compiler
        $Fake.Runs['vesperw.exe no-such-command'].Errors = ''
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ Vesper = $compiler }
        $result.Failure | Should -BeNullOrEmpty
    }

    It 'stops when the build fails' {
        $compiler = Add-Compiler
        $Fake.BuildExit = 1
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ Vesper = $compiler }
        $result.Failure.Message | Should -BeExactly 'building vesperw.exe failed with exit code 1'
        $Fake.Started | Should -BeNullOrEmpty
    }

    # Subsystem 2 is a GUI program and 3 a console one.
    It 'needs <Case>' -ForEach @(
        @{ Case = 'a GUI launcher'; Compiler = 3; Launcher = 3; Started = $true; Message = 'vesperw.exe has PE subsystem 3, expected 2 (GUI)' }
        @{ Case = 'a console compiler'; Compiler = 2; Launcher = 2; Started = $false; Message = 'vesper.exe has PE subsystem 2, expected 3 (console)' }
    ) {
        $compiler = Add-Compiler $Compiler
        $Fake.LauncherSubsystem = $Launcher
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ Vesper = $compiler }
        $result.Failure.Message | Should -BeExactly $Message
        if (!$Started) { $Fake.Started | Should -BeNullOrEmpty }
    }

    It 'needs the same <Case> from both programs' -ForEach @(
        @{ Case = 'exit status'; Run = 'vesperw.exe no-such-command'; Field = 'Code'; Value = 0; Message = 'vesperw.exe no-such-command ended with 0, vesper.exe with 2'; Output = @('vesperw.exe --version : exit 0, same output as vesper.exe') }
        @{ Case = 'output'; Run = 'vesperw.exe --version'; Field = 'Output'; Value = "vesperw`n"; Message = "vesperw.exe --version printed 'vesperw`n', vesper.exe 'vesper 1.0`n'"; Output = @() }
    ) {
        $compiler = Add-Compiler
        $Fake.Runs[$Run][$Field] = $Value
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ Vesper = $compiler }
        $result.Failure.Message | Should -BeExactly $Message
        $result.Output | Should -Be $Output
        Test-Path -LiteralPath $Fake.Work | Should -BeFalse
    }

    It 'stops when the compiler is missing' {
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ Vesper = (Join-Path $TestDrive 'missing.exe') }
        $result.Failure.Message | Should -BeLike '*Cannot find path*'
    }

    It 'leaves a failing compiler to its exit status' {
        $compiler = New-FailingExecutable (Join-Path $TestDrive 'bin') 'vesper'
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ Vesper = $compiler }
        $result.Failure.Message | Should -BeLike 'building vesperw.exe failed with exit code *'
    }
}

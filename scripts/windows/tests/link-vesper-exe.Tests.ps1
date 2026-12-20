BeforeAll {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')
    $script:Script = Get-ScriptUnderTest 'link-vesper-exe.ps1'
    $script:Workspace = (Resolve-Path (Join-Path $WindowsScripts '../..')).Path
    $script:Msvc = Join-Path $TestDrive 'VS\VC\Tools\MSVC\14.40\bin\Hostx64\x64'
    $script:Msvc = $script:Msvc.Replace('/', '\')

    function Get-MsvcTool([string]$Name) {
        return "$script:Msvc\$Name"
    }

    # A machine with Visual Studio at $Fake.Installation, found by vswhere,
    # and with cl.exe on PATH only when $Fake.ClOnPath is set. Get-Command
    # lists $Fake.Commands[name] for each tool, and each MSVC tool exits with
    # $Fake.Status[name].
    function Add-Machine {
        $Fake.Installation = Join-Path $TestDrive 'VS'
        $Fake.ClOnPath = $false
        $Fake.Status = @{}
        $Fake.Commands = @{}
        foreach ($name in 'cl.exe', 'ml64.exe', 'link.exe') {
            $Fake.Commands[$name] = @([pscustomobject]@{ Source = Get-MsvcTool $name })
        }
        Add-FakeTool $script:Vswhere { param($Arguments) $Fake.Installation }
        Add-FakeTool Get-Command {
            param($Arguments)
            if ('-All' -cin $Arguments) {
                $Fake.Commands[$Arguments[0]]
            } elseif ($Fake.ClOnPath) {
                [pscustomobject]@{ Source = 'cl.exe' }
            }
        }
        Add-FakeTool Import-Module
        Add-FakeTool Enter-VsDevShell
        Add-FakeTool 'clang.exe' {
            param($Arguments)
            Save-WorkDirectory $Arguments
            $status = $Fake.Status[[IO.Path]::GetFileName($Arguments[-1])]
            if ($status) { $global:LASTEXITCODE = $status }
        }
        foreach ($name in 'cl.exe', 'ml64.exe') {
            Add-FakeTool (Get-MsvcTool $name) {
                param($Arguments)
                Save-WorkDirectory $Arguments
                $status = $Fake.Status[[IO.Path]::GetFileName($Arguments[-1])]
                if ($status) { $global:LASTEXITCODE = $status }
            }
        }
        Add-FakeTool (Get-MsvcTool 'link.exe') {
            param($Arguments)
            Save-WorkDirectory $Arguments
            $Fake.LinkedInputs = @($Arguments | Where-Object { $_ -like '*package-object-*' } | ForEach-Object { Test-Path -LiteralPath $_ })
            $status = $Fake.Status['link.exe']
            if ($status) { $global:LASTEXITCODE = $status }
        }
    }

    # Notes the temporary directory the script compiles package objects into.
    function global:Save-WorkDirectory([string[]]$Arguments) {
        $compiled = @($Arguments | Where-Object { $_ -like '*package-object-*' })
        if ($compiled) {
            $target = $compiled[0] -replace '^/Fo', ''
            $Fake.Work = Split-Path -Parent $target
            if (-not (Test-Path -LiteralPath $target)) {
                [IO.File]::WriteAllText($target, '')
            }
        }
    }

    function Invoke-Link([string[]]$Plan) {
        $planPath = Join-Path $TestDrive 'vesper.plan'
        [IO.File]::WriteAllLines($planPath, $Plan)
        return Invoke-ScriptUnderTest $script:Script -Parameters @{
            Object = 'in/vesper.obj'
            Plan = $planPath
            Workspace = $script:Workspace
            Out = 'out/vesper.exe'
        }
    }
}

Describe 'link-vesper-exe.ps1' {
    BeforeEach {
        Reset-FakeTool
        $script:Saved = Clear-TestEnvironment @('ProgramFiles(x86)')
        [Environment]::SetEnvironmentVariable('ProgramFiles(x86)', (Join-Path $TestDrive 'Program Files (x86)'))
        $script:Vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
        $script:Workspace = (Join-Path $TestDrive 'ws').Replace('/', '\')
        [void][IO.Directory]::CreateDirectory((Join-Path $TestDrive 'in'))
        [void][IO.Directory]::CreateDirectory((Join-Path $script:Workspace 'packages/pkg'))
        [void][IO.Directory]::CreateDirectory((Join-Path $script:Workspace 'packages/my pkg'))
        [IO.File]::WriteAllText((Join-Path $TestDrive 'in/vesper.obj'), '')
        [IO.File]::WriteAllText((Join-Path $script:Workspace 'packages/pkg/glue.c'), '')
        [IO.File]::WriteAllText((Join-Path $script:Workspace 'packages/pkg/stubs.asm'), '')
        [IO.File]::WriteAllText((Join-Path $script:Workspace 'packages/pkg/extra.obj'), '')
        [IO.File]::WriteAllText((Join-Path $script:Workspace 'packages/pkg/extra.o'), '')
        [IO.File]::WriteAllText((Join-Path $script:Workspace 'packages/pkg/gas.s'), '')
        [IO.File]::WriteAllText((Join-Path $script:Workspace 'packages/pkg/bad.cpp'), '')
        [IO.File]::WriteAllText((Join-Path $script:Workspace 'packages/my pkg/glue.c'), '')
        Push-Location -LiteralPath $TestDrive
        Add-Machine
    }

    AfterEach {
        Pop-Location
        Restore-Environment $script:Saved
        Reset-FakeTool
    }

    It 'links the object, the plan''s package objects and libraries, and the runtime' {
        $Fake.Commands['link.exe'] = @(
            [pscustomobject]@{ Source = 'C:\Program Files\Git\usr\bin\link.exe' }
            [pscustomobject]@{ Source = Get-MsvcTool 'link.exe' }
            [pscustomobject]@{ Source = 'C:\Other\VC\Tools\MSVC\13\link.exe' }
        )
        $result = Invoke-Link @(
            'lib foo s',
            'lib bar d',
            'lib c s',
            'lib m s',
            'lib C s',
            'obj packages/pkg/glue.c',
            'obj packages/pkg/stubs.asm',
            'obj packages/pkg/gas.s',
            'obj packages/pkg/extra.obj',
            'obj packages/pkg/extra.o'
        )
        $result.Failure | Should -BeNullOrEmpty
        $result.ExitCode | Should -Be 0
        $installation = $Fake.Installation
        (Get-FakeCall $script:Vswhere).Arguments | Should -Be @(
            '-latest', '-products', '*', '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64', '-property', 'installationPath'
        )
        (Get-FakeCall Import-Module).Arguments | Should -Be @((Join-Path $installation 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll'))
        (Get-FakeCall Enter-VsDevShell).Arguments | Should -Be @(
            '-VsInstallPath', $installation, '-SkipAutomaticLocation', '-DevCmdArguments', '-arch=x64 -host_arch=x64'
        )
        $lookups = @(Get-FakeCall Get-Command | ForEach-Object { $_.Arguments -join ' ' })
        $lookups | Should -Be @(
            'cl.exe -CommandType Application -ErrorAction SilentlyContinue',
            'cl.exe -CommandType Application -All',
            'ml64.exe -CommandType Application -All',
            'link.exe -CommandType Application -All'
        )
        $work = $Fake.Work
        Split-Path -Leaf $work | Should -BeLike 'vesper-link-*'
        (Get-FakeCall (Get-MsvcTool 'cl.exe')).Arguments | Should -Be @(
            '/nologo', '/c', '/O2', '/MT', "/Fo$(Join-Path $work 'package-object-0.obj')", (Join-Path $script:Workspace 'packages/pkg/glue.c')
        )
        (Get-FakeCall (Get-MsvcTool 'ml64.exe')).Arguments | Should -Be @(
            '/nologo', '/c', "/Fo$(Join-Path $work 'package-object-1.obj')", (Join-Path $script:Workspace 'packages/pkg/stubs.asm')
        )
        (Get-FakeCall 'clang.exe').Arguments | Should -Be @(
            '--target=x86_64-pc-windows-msvc', '-c', '-o', (Join-Path $work 'package-object-2.obj'), (Join-Path $script:Workspace 'packages/pkg/gas.s')
        )
        (Get-FakeCall (Get-MsvcTool 'link.exe')).Arguments | Should -Be @(
            '/NOLOGO', '/SUBSYSTEM:CONSOLE', '/MACHINE:X64', '/STACK:67108864', '/DEBUG:NONE', '/OPT:REF,ICF',
            "/OUT:$(Join-Path $TestDrive 'out/vesper.exe')",
            (Join-Path $TestDrive 'in/vesper.obj'),
            'foo.lib', 'bar.lib', 'C.lib',
            (Join-Path $work 'package-object-0.obj'),
            (Join-Path $work 'package-object-1.obj'),
            (Join-Path $work 'package-object-2.obj'),
            (Join-Path $script:Workspace 'packages/pkg/extra.obj'),
            (Join-Path $script:Workspace 'packages/pkg/extra.o'),
            'libcmt.lib', 'libucrt.lib', 'libvcruntime.lib', 'kernel32.lib'
        )
        $Fake.LinkedInputs | Should -Be @($true, $true, $true)
        Test-Path -LiteralPath $work | Should -BeFalse
    }

    It 'keeps spaces in a package object''s path' {
        $result = Invoke-Link @('obj packages/my pkg/glue.c')
        $result.Failure | Should -BeNullOrEmpty
        (Get-FakeCall (Get-MsvcTool 'cl.exe')).Arguments[-1] | Should -BeExactly (Join-Path $script:Workspace 'packages/my pkg/glue.c')
    }

    It 'uses the MSVC environment already on PATH' {
        $Fake.ClOnPath = $true
        $result = Invoke-Link @('lib foo s')
        $result.Failure | Should -BeNullOrEmpty
        Get-FakeCall $script:Vswhere | Should -BeNullOrEmpty
        Get-FakeCall Import-Module | Should -BeNullOrEmpty
        Get-FakeCall Enter-VsDevShell | Should -BeNullOrEmpty
        (Get-FakeCall (Get-MsvcTool 'link.exe')).Count | Should -Be 1
    }

    It 'needs Visual Studio when vswhere <Case>' -ForEach @(
        @{ Case = 'fails'; Status = 87; Installation = 'C:\VS' }
        @{ Case = 'finds none'; Status = 0; Installation = $null }
    ) {
        $Fake.Installation = $Installation
        Add-FakeTool $script:Vswhere { param($Arguments) $Fake.Installation } -ExitCode $Status
        $result = Invoke-Link @('lib foo s')
        $result.Failure.Message | Should -BeExactly 'Visual Studio with the C++ x64 tools was not found.'
        Get-FakeCall Import-Module | Should -BeNullOrEmpty
    }

    It 'needs vswhere to exit cleanly' {
        $null = New-FailingExecutable (Split-Path -Parent $script:Vswhere) 'vswhere.exe'
        $global:VesperFakeTools.Remove($script:Vswhere)
        $result = Invoke-Link @('lib foo s')
        $result.Failure.Message | Should -BeExactly 'Visual Studio with the C++ x64 tools was not found.'
    }

    It 'takes only the MSVC <Tool>' -ForEach @(
        @{ Tool = 'cl.exe' }
        @{ Tool = 'ml64.exe' }
        @{ Tool = 'link.exe' }
    ) {
        $Fake.Commands[$Tool] = @([pscustomobject]@{ Source = 'C:\Program Files\Git\usr\bin\' + $Tool })
        $result = Invoke-Link @('lib foo s')
        $result.Failure.Message | Should -BeExactly "$Tool was not found in the MSVC tools."
    }

    It 'rejects a malformed plan line <Line>' -ForEach @(
        @{ Line = 'Lib foo s' }
        @{ Line = 'lib foo S' }
        @{ Line = 'Obj foo.obj' }
        @{ Line = 'dll foo' }
    ) {
        $result = Invoke-Link @('obj packages/pkg/glue.c', $Line)
        $result.Failure.Message | Should -BeExactly "malformed link plan line: $Line"
        Get-FakeCall (Get-MsvcTool 'link.exe') | Should -BeNullOrEmpty
        Test-Path -LiteralPath $Fake.Work | Should -BeFalse
    }

    It 'stops when <Tool> fails' -ForEach @(
        @{ Tool = 'cl.exe'; Status = 2; Key = 'glue.c' }
        @{ Tool = 'ml64.exe'; Status = 1; Key = 'stubs.asm' }
        @{ Tool = 'link.exe'; Status = 1120; Key = 'link.exe' }
    ) {
        $Fake.Status[$Key] = $Status
        $result = Invoke-Link @('obj packages/pkg/glue.c', 'obj packages/pkg/stubs.asm')
        $result.Failure.Message | Should -BeExactly "$(Get-MsvcTool $Tool) failed with exit code $Status"
        Test-Path -LiteralPath $Fake.Work | Should -BeFalse
    }

    It 'stops when the object is missing' {
        Remove-Item -LiteralPath (Join-Path $TestDrive 'in/vesper.obj')
        $result = Invoke-Link @('lib foo s')
        $result.Failure.Message | Should -BeLike '*Cannot find path*'
        Get-FakeCall (Get-MsvcTool 'link.exe') | Should -BeNullOrEmpty
    }

    It 'rejects a Cranelift link plan' {
        $result = Invoke-Link @('lib vesper_cranelift s')
        $result.Failure.Message | Should -BeExactly 'SH7 link plan depends on Cranelift: lib vesper_cranelift s'
    }

    It 'rejects an invalid package object path <Path>' -ForEach @(
        @{ Path = '../escape.c' }
        @{ Path = 'a\b.c' }
    ) {
        $result = Invoke-Link @("obj $Path")
        $result.Failure.Message | Should -BeExactly "invalid package object path: $Path"
    }

    It 'rejects a plan with no package inputs' {
        $result = Invoke-Link @('lib c s')
        $result.Failure.Message | Should -BeExactly 'The CLI link plan has no package inputs.'
    }

    It 'rejects an unsupported package object extension' {
        $result = Invoke-Link @('obj packages/pkg/bad.cpp')
        $result.Failure.Message | Should -BeExactly 'unsupported package object: packages/pkg/bad.cpp'
    }
}

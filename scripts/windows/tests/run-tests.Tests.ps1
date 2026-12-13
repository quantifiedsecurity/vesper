BeforeAll {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')
    $script:Script = Join-Path $WindowsScripts 'tests/run-tests.ps1'
    $script:Tests = Join-Path $WindowsScripts 'tests'
    $script:Root = [IO.Path]::GetFullPath((Join-Path $WindowsScripts '../..'))

    $script:Commit = '240b644d2b8c6828afadcd190c21442cf4523de4'
    $script:PSMutant = Join-Path $script:Root "target/psmutant/PSMutant-$script:Commit"
    $script:Manifest = Join-Path $script:PSMutant 'PSMutant.psd1'

    # Pester and PSMutant as this machine has them: Get-Module lists
    # $Fake.Installed[name], Test-Path finds PSMutant when $Fake.Fetched,
    # Invoke-Pester answers $Fake.Result with $Fake.Failed failures, and
    # Invoke-PSMutation exits with $Fake.Mutation.
    function Add-Toolchain {
        $Fake.Installed = @{
            Pester = @([pscustomobject]@{ Version = [version]'5.7.1' })
        }
        $Fake.Result = 'Passed'
        $Fake.Failed = 0
        $Fake.Mutation = 0
        $Fake.Fetched = $true
        Add-FakeTool Get-Module { param($Arguments) $Fake.Installed[$Arguments[2]] }
        Add-FakeTool Install-Module
        Add-FakeTool Test-Path { $Fake.Fetched }
        Add-FakeTool git
        Add-FakeTool Import-Module
        Add-FakeTool New-PesterConfiguration {
            $Fake.Configuration = [pscustomobject]@{
                Run = [pscustomobject]@{ Path = $null; PassThru = $null }
            }
            $Fake.Configuration
        }
        Add-FakeTool Invoke-Pester {
            [pscustomobject]@{ Result = $Fake.Result; FailedCount = $Fake.Failed }
        }
        Add-FakeTool Invoke-PSMutation {
            [pscustomobject]@{ ExitCode = $Fake.Mutation }
        }
    }

    function Get-Line([string]$Name) {
        return @(Get-FakeCall $Name | ForEach-Object { $_.Arguments -join ' ' })
    }
}

Describe 'run-tests.ps1' {
    BeforeEach {
        Reset-FakeTool
        Add-Toolchain
    }

    AfterEach {
        Reset-FakeTool
    }

    It 'runs the tests and then the mutation run with the pinned tools' {
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure | Should -BeNullOrEmpty
        $result.ExitCode | Should -Be 0
        Get-Line Get-Module | Should -Be @('-ListAvailable -Name Pester')
        Get-FakeCall Install-Module | Should -BeNullOrEmpty
        Get-Line Test-Path | Should -Be @("-LiteralPath $script:Manifest")
        Get-FakeCall git | Should -BeNullOrEmpty
        Get-Line Import-Module | Should -Be @('-Name Pester -RequiredVersion 5.7.1', "-Name $script:Manifest -RequiredVersion 0.9.3")
        $Fake.Configuration.Run.Path | Should -Be $script:Tests
        $Fake.Configuration.Run.PassThru | Should -BeTrue
        (Get-FakeCall Invoke-Pester).Arguments | Should -Be @('-Configuration', '@{Run=}')
        $mutation = Get-FakeCall Invoke-PSMutation
        $mutation.Arguments | Should -Be @('-ConfigFile', (Join-Path $script:Tests 'psmutant.config.json'))
        $mutation.Location | Should -Be $script:Root
    }

    It 'installs the pinned Pester when this machine lacks it' {
        $Fake.Installed.Pester = @([pscustomobject]@{ Version = [version]'5.7.0' }, [pscustomobject]@{ Version = [version]'5.7.10' })
        $result = Invoke-ScriptUnderTest $script:Script
        $result.ExitCode | Should -Be 0
        Get-Line Install-Module | Should -Be @('-Name Pester -RequiredVersion 5.7.1 -Repository PSGallery -Scope CurrentUser -Force -SkipPublisherCheck')
    }

    It 'fetches PSMutant at the pinned commit when it is missing' {
        $Fake.Fetched = $false
        $result = Invoke-ScriptUnderTest $script:Script
        $result.ExitCode | Should -Be 0
        Get-Line git | Should -Be @(
            "init --quiet $script:PSMutant",
            "-C $script:PSMutant fetch --quiet --depth 1 https://github.com/Fortigi/PSMutant.git $script:Commit",
            "-C $script:PSMutant checkout --quiet FETCH_HEAD"
        )
        (Get-Line Import-Module)[1] | Should -Be "-Name $script:Manifest -RequiredVersion 0.9.3"
    }

    It 'stops when fetching PSMutant fails' {
        $Fake.Fetched = $false
        Remove-FakeTool git
        $path = $env:PATH
        try {
            $bin = Join-Path $TestDrive 'failing-git'
            $null = New-FailingExecutable $bin 'git'
            $env:PATH = $bin + [IO.Path]::PathSeparator + $path
            $result = Invoke-ScriptUnderTest $script:Script
        } finally {
            $env:PATH = $path
        }
        $result.Failure | Should -Not -BeNullOrEmpty
        Get-Line Import-Module | Should -Be @('-Name Pester -RequiredVersion 5.7.1')
        Get-FakeCall Invoke-PSMutation | Should -BeNullOrEmpty
    }

    It 'fails without the mutation run when Pester reports <Result>' -ForEach @(
        @{ Result = 'Failed'; Failed = 2 }
        @{ Result = 'passed'; Failed = 0 }
        @{ Result = 'NotRun'; Failed = 0 }
    ) {
        $Fake.Result = $Result
        $Fake.Failed = $Failed
        $result = Invoke-ScriptUnderTest $script:Script
        $result.ExitCode | Should -Be 1
        $result.Errors | Should -BeExactly ("PowerShell tests did not pass: $Failed failed" + [Environment]::NewLine)
        Get-FakeCall Invoke-PSMutation | Should -BeNullOrEmpty
        Get-Line Import-Module | Should -Be @('-Name Pester -RequiredVersion 5.7.1')
    }

    It 'skips the mutation run when asked' {
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ SkipMutation = $true }
        $result.ExitCode | Should -Be 0
        Get-FakeCall Invoke-PSMutation | Should -BeNullOrEmpty
        Get-Line Import-Module | Should -Be @('-Name Pester -RequiredVersion 5.7.1')
    }

    It 'exits with the mutation run''s status <Status>' -ForEach @(
        @{ Status = 0 }
        @{ Status = 1 }
        @{ Status = 3 }
    ) {
        $Fake.Mutation = $Status
        $result = Invoke-ScriptUnderTest $script:Script
        $result.ExitCode | Should -Be $Status
    }

    It 'stops at the first error a command reports' {
        Add-FakeTool Install-Module { Write-Error 'the gallery is unreachable' }
        $Fake.Installed.Pester = @()
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeLike '*the gallery is unreachable*'
        Get-FakeCall Import-Module | Should -BeNullOrEmpty
    }
}

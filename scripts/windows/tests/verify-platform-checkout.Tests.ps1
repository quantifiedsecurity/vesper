# The commits are needed when the data-driven tests are discovered.
BeforeDiscovery {
    $Expected = '0123456789abcdef0123456789abcdef01234567'
    $Other = 'fedcba9876543210fedcba9876543210fedcba98'
}

BeforeAll {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')
    $script:Script = Get-ScriptUnderTest 'verify-platform-checkout.ps1'
    $script:Expected = '0123456789abcdef0123456789abcdef01234567'
    $script:Other = 'fedcba9876543210fedcba9876543210fedcba98'
}

Describe 'verify-platform-checkout.ps1' {
    BeforeEach {
        Reset-FakeTool
        $script:Saved = Clear-TestEnvironment @('EXPECTED_SHA', 'PLATFORM_WORKSPACE')
        $env:EXPECTED_SHA = $script:Expected
        $Fake.Head = $script:Expected
    }

    AfterEach {
        Restore-Environment $script:Saved
        Reset-FakeTool
    }

    It 'needs EXPECTED_SHA' {
        $env:EXPECTED_SHA = $null
        Add-FakeTool git { $Fake.Head }
        $result = Invoke-ScriptUnderTest $script:Script
        $result.ExitCode | Should -Be 2
        $result.Errors | Should -BeExactly ('EXPECTED_SHA is required' + [Environment]::NewLine)
        Get-FakeCall git | Should -BeNullOrEmpty
    }

    It 'passes when the platform workspace is checked out at the expected commit' {
        $env:PLATFORM_WORKSPACE = $TestDrive
        $Fake.Head = "$script:Expected`n"
        Add-FakeTool git { $Fake.Head }
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure | Should -BeNullOrEmpty
        $result.ExitCode | Should -Be 0
        $result.Errors | Should -BeNullOrEmpty
        $result.Output | Should -BeNullOrEmpty
        (Get-FakeCall git).Arguments | Should -Be @('-C', $TestDrive, 'rev-parse', 'HEAD')
    }

    It 'reads the checkout two directories above the script without a platform workspace' {
        Add-FakeTool git { $Fake.Head }
        $result = Invoke-ScriptUnderTest $script:Script
        $result.ExitCode | Should -Be 0
        (Get-FakeCall git).Arguments | Should -Be @('-C', (Join-Path $WindowsScripts '../..'), 'rev-parse', 'HEAD')
    }

    It 'exits with status <Status> when git fails and prints <Case>' -ForEach @(
        @{ Case = 'an error'; Status = 1; Head = 'fatal: not a git repository' }
        @{ Case = 'the expected commit'; Status = 128; Head = $Expected }
    ) {
        $Fake.Head = $Head
        Add-FakeTool git { $Fake.Head } -ExitCode $Status
        $result = Invoke-ScriptUnderTest $script:Script
        $result.ExitCode | Should -Be $Status
        $result.Errors | Should -BeNullOrEmpty
    }

    It 'refuses <Case>' -ForEach @(
        @{ Case = 'a different commit'; Head = $Other }
        @{ Case = 'the expected commit in upper case'; Head = $Expected.ToUpperInvariant() }
    ) {
        $Fake.Head = $Head
        Add-FakeTool git { $Fake.Head }
        $result = Invoke-ScriptUnderTest $script:Script
        $result.ExitCode | Should -Be 2
        $result.Errors | Should -BeExactly ("expected checkout $script:Expected, found $Head" + [Environment]::NewLine)
    }

    It 'stops at the first error a command reports' {
        Add-FakeTool git { Write-Error 'git could not start'; $Fake.Head }
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeLike '*git could not start*'
    }
}

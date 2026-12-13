BeforeAll {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')
    $script:Script = Get-ScriptUnderTest 'configure-bazel.ps1'
    # The script writes user.bazelrc at the root of the checkout it sits in.
    $script:Bazelrc = Join-Path $WindowsScripts '../../user.bazelrc'
    $script:Baseline = "common --config=ci`nstartup --output_user_root=C:/_bzl`ncommon --repo_env=BAZEL_MSVC_RUNTIME_VISUAL_STUDIO_EULA=1`n"
}

Describe 'configure-bazel.ps1' {
    BeforeEach {
        Reset-FakeTool
        $script:Saved = Clear-TestEnvironment @('BUILDBUDDY_API_KEY')
        $script:Previous = if ([IO.File]::Exists($script:Bazelrc)) { [IO.File]::ReadAllBytes($script:Bazelrc) }
    }

    AfterEach {
        Restore-Environment $script:Saved
        if ($null -ne $script:Previous) {
            [IO.File]::WriteAllBytes($script:Bazelrc, $script:Previous)
        } elseif ([IO.File]::Exists($script:Bazelrc)) {
            [IO.File]::Delete($script:Bazelrc)
        }
    }

    It 'uses the GitHub Actions disk cache when the BuildBuddy key is <Case>' -ForEach @(
        @{ Case = 'unset'; Key = $null; Previous = $null }
        @{ Case = 'empty'; Key = ''; Previous = "stale`n" }
    ) {
        if ($null -ne $Previous) { [IO.File]::WriteAllText($script:Bazelrc, $Previous) }
        $env:BUILDBUDDY_API_KEY = $Key
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure | Should -BeNullOrEmpty
        $result.Output | Should -Be @('BuildBuddy: no API key, using the GitHub Actions disk cache')
        [IO.File]::ReadAllText($script:Bazelrc) | Should -BeExactly $script:Baseline
    }

    It 'enables BuildBuddy with the key and keeps the key out of its output' {
        $env:BUILDBUDDY_API_KEY = 'fixture-api-key'
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Output | Should -Be @('BuildBuddy: enabled (results link is printed by each Bazel command)')
        $expected = $script:Baseline + "common --config=buildbuddy`ncommon --remote_header=x-buildbuddy-api-key=fixture-api-key`ncommon --build_metadata=ROLE=CI`n"
        [IO.File]::ReadAllText($script:Bazelrc) | Should -BeExactly $expected
    }

    It 'stops at the first error a command reports' {
        Add-FakeTool Join-Path { Write-Error 'no such drive' }
        $result = Invoke-ScriptUnderTest $script:Script
        $result.Failure.Message | Should -BeLike '*no such drive*'
        $result.Output | Should -BeNullOrEmpty
    }
}

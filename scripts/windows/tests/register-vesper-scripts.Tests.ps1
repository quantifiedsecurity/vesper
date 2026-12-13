BeforeAll {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')
    $script:Script = Get-ScriptUnderTest 'register-vesper-scripts.ps1'
    $script:Classes = 'HKCU:\Software\Classes'
    $script:Keys = @(
        'HKCU:\Software\Classes\.ves'
        'HKCU:\Software\Classes\Vesper.Script.1'
        'HKCU:\Software\Classes\Vesper.Script.1\shell'
        'HKCU:\Software\Classes\Vesper.Script.1\shell\open'
        'HKCU:\Software\Classes\Vesper.Script.1\shell\open\command'
    )

    # Stands in for the registry and the environment: Join-Path joins with a
    # backslash as on Windows, where HKCU: exists, and Test-Path finds the keys
    # in $Fake.Existing.
    function Add-RegistryFake {
        Add-FakeTool Join-Path { param($Arguments) $Arguments[0] + '\' + $Arguments[1] }
        Add-FakeTool Test-Path { param($Arguments) $Arguments[1] -cin $Fake.Existing }
        Add-FakeTool New-Item { param($Arguments) [pscustomobject]@{ Path = $Arguments[1] } }
        Add-FakeTool Set-Item
        Add-FakeTool Get-PathExtension { param($Arguments) $Fake.PathExt[$Arguments[0]] }
        Add-FakeTool Set-UserPathExtension
    }

    function New-Compiler([string]$Name = 'vesper.exe') {
        $directory = Join-Path $TestDrive ([guid]::NewGuid())
        [void][IO.Directory]::CreateDirectory($directory)
        $path = Join-Path $directory $Name
        [IO.File]::WriteAllText($path, '')
        return $path
    }
}

Describe 'register-vesper-scripts.ps1' {
    BeforeEach {
        Reset-FakeTool
        $Fake.Existing = @()
        $Fake.PathExt = @{ User = '.COM;.EXE'; Machine = '.COM;.EXE;.BAT;.CMD' }
        Add-RegistryFake
    }

    AfterEach {
        Reset-FakeTool
    }

    It 'registers .ves for the current user and adds it to the user PATHEXT' {
        $compiler = New-Compiler
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ VesperPath = $compiler }
        $result.Failure | Should -BeNullOrEmpty
        $result.Output | Should -BeNullOrEmpty
        (Get-FakeCall Test-Path).Arguments | Should -Be ($script:Keys | ForEach-Object { '-LiteralPath', $_ })
        (Get-FakeCall New-Item).Arguments | Should -Be ($script:Keys | ForEach-Object { '-Path', $_, '-Force' })
        $values = Get-FakeCall Set-Item
        $values.Count | Should -Be 3
        $values[0].Arguments | Should -Be @('-LiteralPath', $script:Keys[0], '-Value', 'Vesper.Script.1')
        $values[1].Arguments | Should -Be @('-LiteralPath', $script:Keys[1], '-Value', 'Vesper script')
        $values[2].Arguments | Should -Be @('-LiteralPath', $script:Keys[4], '-Value', ('"{0}" "%1" %*' -f $compiler))
        (Get-FakeCall Get-PathExtension).Arguments | Should -Be @('User')
        (Get-FakeCall Set-UserPathExtension).Arguments | Should -Be @('.COM;.EXE;.VES')
    }

    It 'creates only the keys that are missing' {
        $Fake.Existing = @($script:Keys[0], $script:Keys[2])
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ VesperPath = (New-Compiler) }
        $result.Failure | Should -BeNullOrEmpty
        (Get-FakeCall New-Item).Arguments | Should -Be @('-Path', $script:Keys[1], '-Force', '-Path', $script:Keys[3], '-Force', '-Path', $script:Keys[4], '-Force')
        (Get-FakeCall Set-Item).Count | Should -Be 3
    }

    It 'writes <Written> to the user PATHEXT when it holds <User>' -ForEach @(
        @{ User = ''; Read = @('User', 'Machine'); Written = '.COM;.EXE;.BAT;.CMD;.VES' }
        @{ User = $null; Read = @('User', 'Machine'); Written = '.COM;.EXE;.BAT;.CMD;.VES' }
        @{ User = ';.COM;;.EXE;'; Read = @('User'); Written = '.COM;.EXE;.VES' }
    ) {
        $Fake.PathExt.User = $User
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ VesperPath = (New-Compiler) }
        $result.Failure | Should -BeNullOrEmpty
        (Get-FakeCall Get-PathExtension).Arguments | Should -Be $Read
        (Get-FakeCall Set-UserPathExtension).Arguments | Should -Be @($Written)
    }

    It 'leaves a user PATHEXT that already lists .ves as <User>' -ForEach @(
        @{ User = '.COM;.Ves;.EXE' }
        @{ User = '.VES' }
        @{ User = '.COM;.ves' }
    ) {
        $Fake.PathExt.User = $User
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ VesperPath = (New-Compiler) }
        $result.Failure | Should -BeNullOrEmpty
        Get-FakeCall Set-UserPathExtension | Should -BeNullOrEmpty
    }

    It 'changes nothing under -WhatIf' {
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ VesperPath = (New-Compiler); WhatIf = $true }
        $result.Failure | Should -BeNullOrEmpty
        $global:VesperFakeCalls.Name | Should -Not -Contain 'New-Item'
        $global:VesperFakeCalls.Name | Should -Not -Contain 'Set-Item'
        $global:VesperFakeCalls.Name | Should -Not -Contain 'Set-UserPathExtension'
    }

    It 'refuses <Case>' -ForEach @(
        @{ Case = 'a file with another name'; Name = 'vesperw.exe'; Directory = $false }
        @{ Case = 'a directory named vesper.exe'; Name = 'vesper.exe'; Directory = $true }
    ) {
        $path = if ($Directory) {
            $folder = [IO.Path]::Combine($TestDrive, [guid]::NewGuid().ToString(), $Name)
            [void][IO.Directory]::CreateDirectory($folder)
            $folder
        } else {
            New-Compiler $Name
        }
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ VesperPath = $path }
        $result.Failure.Message | Should -BeExactly 'VesperPath must name an installed vesper.exe.'
        $global:VesperFakeCalls.Name | Should -Not -Contain 'Test-Path'
    }

    It 'stops at the first error a command reports' {
        $missing = Join-Path $TestDrive 'missing/vesper.exe'
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ VesperPath = $missing }
        $result.Failure.Message | Should -BeLike "*Cannot find path*"
        $global:VesperFakeCalls | Should -BeNullOrEmpty
    }

    # Off Windows, .NET keeps no user or machine environment: reading either
    # gives nothing and writing the user's is ignored, so the real functions
    # run safely here. On Windows they would change the user's PATHEXT.
    It 'reads and writes PATHEXT through .NET' -Skip:$IsWindows {
        Remove-FakeTool 'Get-PathExtension'
        Remove-FakeTool 'Set-UserPathExtension'
        $result = Invoke-ScriptUnderTest $script:Script -Parameters @{ VesperPath = (New-Compiler) }
        $result.Failure | Should -BeNullOrEmpty
        (Get-FakeCall Set-Item).Count | Should -Be 3
    }
}

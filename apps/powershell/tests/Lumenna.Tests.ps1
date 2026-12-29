# The PowerShell module against the real `lum rpc`: that its cmdlets are the assistant table's
# operations, every one, as AssistantIntentTests and AppFunctionsTest hold App Intents and App
# Functions to it; and that they work, against a temporary profile. Pester 5, on Windows
# PowerShell 5.1 and PowerShell 7 alike (run.ps1 runs it). ASCII only: 5.1 reads a file without a
# byte order mark in the system's code page.

BeforeAll {
    $root = (Resolve-Path (Join-Path $PSScriptRoot '../../..')).Path
    # The lum this tree builds, ahead of any installed.
    $debug = Join-Path $root 'target/debug'
    if (Test-Path -LiteralPath $debug) { $env:PATH = $debug + [IO.Path]::PathSeparator + $env:PATH }
    $script:lum = @(Get-Command -Name lum -CommandType Application)[0].Path
    $script:manifest = Join-Path $root 'apps/powershell/Lumenna/Lumenna.psd1'
    $script:module = Import-Module $manifest -Force -PassThru
    $script:helpers = @('Get-LumennaOperation', 'Invoke-LumennaOperation')

    function New-Profile {
        $directory = Join-Path ([IO.Path]::GetTempPath()) "lumenna-pester-$([guid]::NewGuid())"
        New-Item -ItemType Directory -Path $directory | Out-Null
        $directory
    }

    # Stops the module's servers, so a profile's files can be deleted, and deletes it.
    function Remove-Profile([string] $directory) {
        & $module { Stop-LumennaServers }
        Remove-Item -LiteralPath $directory -Recurse -Force -ErrorAction SilentlyContinue
    }

    # The module's servers' process ids.
    function Get-ServerIds {
        @(& $module { $script:Servers.Values | ForEach-Object { $_.Process.Id } })
    }

    $script:savedProfile = $env:LUMENNA_PROFILE
    $script:savedBackups = $env:LUMENNA_BACKUP_DIR
    # Never the person's own store, even for reading the table.
    $env:LUMENNA_PROFILE = New-Profile
    $env:LUMENNA_BACKUP_DIR = Join-Path $env:LUMENNA_PROFILE 'backups'
    $script:tableProfile = $env:LUMENNA_PROFILE
    # The table as the module reads it, over its own `lum rpc`.
    $script:table = @((& $module { Invoke-LumennaRpc -Method 'assist.list' }).result.operations)
    $script:mapping = & $module { $script:Operations }

    # The table's words as the help says them: another operation by its cmdlet.
    function ConvertTo-Help([string] $text) {
        [regex]::Replace($text, '`([a-z_]+)`', {
                param($match)
                $known = $mapping[$match.Groups[1].Value]
                if (-not $known) { $match.Value } elseif ($known.Switch) { "$($known.Cmdlet) -$($known.Switch)" } else { $known.Cmdlet }
            })
    }

    $script:shell = (Get-Process -Id $PID).Path
    # Runs a line in another process of this same PowerShell, with no one to answer a prompt,
    # removing the module after so its `lum rpc` stops with it. Through files, not 2>&1: Windows
    # PowerShell 5.1 makes a native command's error output an error of its own here, which the
    # prompt it refuses would be. Waited for alone, within a minute: 5.1's Start-Process -Wait
    # waits for every process the child started too.
    function Invoke-Unattended([string] $line) {
        $script = "Import-Module '$($manifest.Replace("'", "''"))'; $line; Remove-Module Lumenna"
        $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($script))
        $said = Join-Path ([IO.Path]::GetTempPath()) "lumenna-pester-$([guid]::NewGuid())"
        try {
            $child = Start-Process -FilePath $shell -ArgumentList '-NoProfile', '-NonInteractive', '-EncodedCommand', $encoded `
                -PassThru -NoNewWindow -RedirectStandardOutput "$said.out" -RedirectStandardError "$said.err"
            if (-not $child.WaitForExit(60000)) {
                $child.Kill()
                throw "$line did not finish within a minute: $(Get-Content -Raw "$said.out", "$said.err" -ErrorAction SilentlyContinue)"
            }
        } finally {
            Remove-Item -LiteralPath "$said.out", "$said.err" -ErrorAction SilentlyContinue
        }
    }

}

AfterAll {
    Remove-Profile $tableProfile
    $env:LUMENNA_PROFILE = $savedProfile
    $env:LUMENNA_BACKUP_DIR = $savedBackups
}

Describe 'The cmdlets are the assistant table''s operations' {
    It 'are what Write-Operations.ps1 writes from the table as it is now' {
        { & (Join-Path $root 'apps/powershell/Write-Operations.ps1') -Lum $lum -Check } | Should -Not -Throw
    }

    It 'has a cmdlet for every operation assist.list names' {
        $table.Count | Should -BeGreaterThan 20
        $missing = @($table | Where-Object { -not $mapping.Contains($_.id) } | ForEach-Object { $_.id })
        $missing | Should -BeNullOrEmpty -Because 'each operation needs a cmdlet in Cmdlets.psd1'
        foreach ($op in $table) {
            $known = $mapping[$op.id]
            $command = Get-Command -Module Lumenna -Name $known.Cmdlet -ErrorAction SilentlyContinue
            $command | Should -Not -BeNullOrEmpty -Because "$($op.id) runs as $($known.Cmdlet)"
            if ($known.Switch) { $command.Parameters.Keys | Should -Contain $known.Switch }
        }
    }

    It 'runs an operation the table has from every cmdlet but the module''s own two' {
        $ids = @($table | ForEach-Object { $_.id })
        foreach ($id in $mapping.Keys) { $ids | Should -Contain $id -Because 'a cmdlet whose operation is gone has nothing to run' }
        $cmdlets = @($mapping.Values | ForEach-Object { $_.Cmdlet } | Sort-Object -Unique)
        $exported = @($module.ExportedFunctions.Keys | Sort-Object)
        $exported | Should -Be @(($cmdlets + $helpers) | Sort-Object)
    }

    It 'exports from the manifest exactly the cmdlets there are' {
        $listed = (Import-PowerShellDataFile $manifest).FunctionsToExport
        @($listed | Sort-Object) | Should -Be @($module.ExportedFunctions.Keys | Sort-Object)
    }

    It 'names every cmdlet with a verb PowerShell approves' {
        $approved = @(Get-Verb | ForEach-Object { $_.Verb })
        foreach ($name in $module.ExportedFunctions.Keys) { $approved | Should -Contain ($name -split '-')[0] }
    }

    It 'says the table''s words as its help' {
        foreach ($op in $table) {
            $known = $mapping[$op.id]
            $help = Get-Help $known.Cmdlet
            # Matched as text: the table's backticks and question marks are wildcards to -BeLike.
            $help.Synopsis | Should -Match ([regex]::Escape($op.title))
            (@($help.description | ForEach-Object { $_.Text }) -join "`n") | Should -Match ([regex]::Escape((ConvertTo-Help $op.description)))
            # A parameter shared with the cmdlet's first operation is said in that one's words.
            if ($known.Switch) { continue }
            foreach ($parameter in $op.parameters) {
                if ($parameter.name -eq 'confirm') { continue }
                $name = @($known.Names.Keys | Where-Object { $known.Names[$_] -eq $parameter.name })[0]
                $said = @((Get-Help $known.Cmdlet -Parameter $name).description | ForEach-Object { $_.Text }) -join ''
                $said | Should -Be (ConvertTo-Help $parameter.description) -Because "$($known.Cmdlet) -$name"
            }
        }
    }

    It 'takes each parameter as the type its kind is' {
        $types = @{
            flag = [switch]; minutes = [int]; number = [int]; priority = [int]; labels = [string[]]; fields = [string[]]
            replan = [psobject]; day_plan = [psobject]; replan_changes = [psobject[]]; day_plan_sittings = [psobject[]]
        }
        foreach ($op in $table) {
            $known = $mapping[$op.id]
            $command = Get-Command $known.Cmdlet
            foreach ($parameter in $op.parameters) {
                if ($parameter.name -eq 'confirm') { continue }
                $name = @($known.Names.Keys | Where-Object { $known.Names[$_] -eq $parameter.name })[0]
                $expected = if ($types.ContainsKey($parameter.kind)) { $types[$parameter.kind] } else { [string] }
                $command.Parameters[$name].ParameterType | Should -Be $expected -Because "$($known.Cmdlet) -$name is $($parameter.kind)"
                $command.Parameters[$name].Attributes.Where({ $_ -is [System.Management.Automation.ParameterAttribute] }).Mandatory |
                    Should -Contain (-not $parameter.optional)
            }
        }
    }

    It 'runs the operation a switch picks only when the switch is true, not whenever it is given' {
        Mock Invoke-LumennaAssist -ModuleName Lumenna { $Operation }
        $switched = @($mapping.Keys | Where-Object { $mapping[$_].Switch })
        $switched.Count | Should -BeGreaterThan 0
        foreach ($id in $switched) {
            $known = $mapping[$id]
            $base = @($mapping.Keys | Where-Object { $mapping[$_].Cmdlet -eq $known.Cmdlet -and -not $mapping[$_].Switch })[0]
            $given = @{}
            foreach ($parameter in @($table | Where-Object { $_.id -eq $id })[0].parameters) {
                if (-not $parameter.optional) { $given[@($known.Names.Keys | Where-Object { $known.Names[$_] -eq $parameter.name })[0]] = 'x' }
            }
            foreach ($value in $false, $null, [switch] $false) {
                $given[$known.Switch] = $value
                & $known.Cmdlet @given | Should -Be $base
            }
            $given[$known.Switch] = $true
            & $known.Cmdlet @given | Should -Be $id
            $given.Remove($known.Switch)
            & $known.Cmdlet @given | Should -Be $base
        }
    }

    It 'offers -WhatIf and -Confirm on whatever writes, erasing for good at ConfirmImpact High' {
        foreach ($op in $table) {
            $known = $mapping[$op.id]
            $binding = (Get-Command $known.Cmdlet).ScriptBlock.Attributes.Where({ $_ -is [System.Management.Automation.CmdletBindingAttribute] })[0]
            $binding.SupportsShouldProcess | Should -Be ([bool] (@($mapping.Values | Where-Object { $_.Cmdlet -eq $known.Cmdlet -and $_.Writes }).Count)) -Because $known.Cmdlet
            if ($op.confirms -and -not $known.Switch) { $binding.ConfirmImpact | Should -Be 'High' -Because $known.Cmdlet }
        }
    }
}

Describe 'Round trips' {
    BeforeEach {
        $env:LUMENNA_PROFILE = New-Profile
        $env:LUMENNA_BACKUP_DIR = Join-Path $env:LUMENNA_PROFILE 'backups'
    }

    AfterEach {
        Remove-Profile $env:LUMENNA_PROFILE
    }

    It 'adds, lists and completes down the pipeline, binding each task''s id' {
        $added = Add-LumennaTask 'call the bank @calls p1'
        $added.PSObject.TypeNames[0] | Should -Be 'Lumenna.Change'
        $added.changed | Should -BeTrue
        Add-LumennaTask 'phone the dentist @calls' | Out-Null
        Add-LumennaTask 'water the plants' | Out-Null

        $calls = @(Get-LumennaTask -Filter '@calls')
        $calls.Count | Should -Be 2
        $calls[0].PSObject.TypeNames[0] | Should -Be 'Lumenna.Row'
        $calls[0].id | Should -Be $added.task.id

        $done = @(Get-LumennaTask -Filter '@calls' | Complete-LumennaTask)
        $done.Count | Should -Be 2
        @(Get-LumennaTask | ForEach-Object { $_.title }) | Should -Be @('water the plants')
        @(Get-LumennaTask -Filter '@calls').Count | Should -Be 0
    }

    It 'keeps words outside ASCII whole both ways' {
        $title = "caf$([char] 0xE9) with Zo$([char] 0xEB)"
        (Add-LumennaTask $title).task.title | Should -Be $title
        (Get-LumennaTask)[0].title | Should -Be $title
    }

    It 'edits only what it is given, labels as a list' {
        $id = (Add-LumennaTask 'review the report').task.id
        Set-LumennaTask $id -Priority 2 -Labels 'work', 'reading' -WarningAction SilentlyContinue | Out-Null
        $task = Get-LumennaTaskDetail $id
        $task.priority | Should -Be 2
        @($task.labels | Sort-Object) | Should -Be @('reading', 'work')
        $task.title | Should -Be 'review the report'
        Set-LumennaTask $id -Labels 'work' | Out-Null
        @((Get-LumennaTaskDetail $id).labels) | Should -Be @('work')
    }

    It 'gives a task fields of its own, each as its name and what it says' {
        $id = (Add-LumennaTask 'send the bill').task.id
        Set-LumennaTask $id -Fields 'Client=Acme, of Leeds', 'Invoice number=12' | Out-Null
        @((Get-LumennaTaskDetail $id).fields | ForEach-Object { "$($_.name): $($_.text)" }) | Should -Be @('Client: Acme, of Leeds', 'Invoice number: 12')
        Set-LumennaTask $id -Fields 'Client=' | Out-Null
        @((Get-LumennaTaskDetail $id).fields).Count | Should -Be 1
        @(Get-LumennaTask -Filter '"Invoice number"=12').Count | Should -Be 1
    }

    It 'trashes and restores' {
        $id = (Add-LumennaTask 'trash me').task.id
        Get-LumennaTask | Remove-LumennaTask | Out-Null
        @(Get-LumennaTask).Count | Should -Be 0
        @(Get-LumennaTask -Filter deleted | ForEach-Object { $_.id }) | Should -Be @($id)
        Get-LumennaTask -Filter deleted | Restore-LumennaTask | Out-Null
        @(Get-LumennaTask | ForEach-Object { $_.id }) | Should -Be @($id)
    }

    It 'changes nothing with -WhatIf' {
        $id = (Add-LumennaTask 'keep me').task.id
        Remove-LumennaTask $id -WhatIf
        Set-LumennaTask $id -Title 'renamed' -WhatIf
        Complete-LumennaTask $id -WhatIf
        @(Get-LumennaTask | ForEach-Object { $_.title }) | Should -Be @('keep me')
        Remove-LumennaTask $id | Out-Null
        Remove-LumennaTask $id -Permanently -WhatIf
        Clear-LumennaTrash -WhatIf
        @(Get-LumennaTask -Filter deleted | ForEach-Object { $_.id }) | Should -Be @($id)
    }

    It 'asks before erasing permanently, and with -Confirm:$false erases' {
        $id = (Add-LumennaTask 'erase me').task.id
        # Trashing asks nothing, so it goes ahead where no one could answer.
        Invoke-Unattended "Remove-LumennaTask '$id'"
        @(Get-LumennaTask -Filter deleted | ForEach-Object { $_.id }) | Should -Be @($id)
        # Erasing asks, so where no one can answer it is not done.
        Invoke-Unattended "Remove-LumennaTask '$id' -Permanently"
        Invoke-Unattended 'Clear-LumennaTrash'
        @(Get-LumennaTask -Filter deleted | ForEach-Object { $_.id }) | Should -Be @($id)

        $erased = Remove-LumennaTask $id -Permanently -Confirm:$false
        $erased.changed | Should -BeTrue
        @(Get-LumennaTask -Filter deleted).Count | Should -Be 0
    }

    It 'erases nothing permanently when -Permanently is given as false, typed or splatted' {
        $id = (Add-LumennaTask 'keep me in the trash').task.id
        Remove-LumennaTask $id | Out-Null
        Remove-LumennaTask $id -Permanently:$false -Confirm:$false -ErrorAction SilentlyContinue | Out-Null
        foreach ($given in $false, $null, [switch] $false) {
            $splat = @{ Id = $id; Permanently = $given; Confirm = $false }
            Remove-LumennaTask @splat -ErrorAction SilentlyContinue | Out-Null
        }
        @(Get-LumennaTask -Filter deleted | ForEach-Object { $_.id }) | Should -Be @($id)
        Restore-LumennaTask $id | Out-Null
        @(Get-LumennaTask | ForEach-Object { $_.title }) | Should -Be @('keep me in the trash')
    }

    It 'changes nothing for a function run with -WhatIf, which says so in its own scope alone' {
        $id = (Add-LumennaTask 'keep me').task.id
        Remove-LumennaTask $id | Out-Null
        function Clear-Old {
            [CmdletBinding(SupportsShouldProcess = $true)]
            param([switch] $Really)
            if ($Really) { return Restore-LumennaTask $id -WhatIf:$false }
            Remove-LumennaTask $id -Permanently -Confirm:$false
            Clear-LumennaTrash -Confirm:$false
            $id | ForEach-Object { [pscustomobject] @{ id = $_ } } | Restore-LumennaTask
        }
        Clear-Old -WhatIf | Should -BeNullOrEmpty
        @(Get-LumennaTask -Filter deleted | ForEach-Object { $_.id }) | Should -Be @($id)
        # What is told to go ahead anyway does.
        (Clear-Old -Really -WhatIf).changed | Should -BeTrue
    }

    It 'says a refusal as an error record carrying the core''s sentence' {
        $errors = $null
        $result = Complete-LumennaTask -Id 'nothing-like-this' -ErrorAction SilentlyContinue -ErrorVariable errors
        $result | Should -BeNullOrEmpty
        $errors.Count | Should -Be 1
        $errors[0] | Should -BeOfType [System.Management.Automation.ErrorRecord]
        $errors[0].FullyQualifiedErrorId | Should -BeLike 'Lumenna.complete_task,*'
        $errors[0].Exception.Message | Should -BeLike '*nothing-like-this*'
        $errors[0].Exception.Message | Should -Not -BeLike 'lum:*'
        $errors[0].TargetObject | Should -Be 'nothing-like-this'
        { Complete-LumennaTask -Id 'nothing-like-this' -ErrorAction Stop } | Should -Throw
    }

    It 'uses the profile -Profile names, else LUMENNA_PROFILE' {
        $other = New-Profile
        try {
            Add-LumennaTask 'somewhere else' -Profile $other | Out-Null
            @(Get-LumennaTask -Profile $other | ForEach-Object { $_.title }) | Should -Be @('somewhere else')
            @(Get-LumennaTask).Count | Should -Be 0
        } finally {
            Remove-Profile $other
        }
    }

    It 'keeps a server for each of two profiles whose names differ only in their capitals' {
        $parent = New-Profile
        try {
            $upper = Join-Path $parent 'Work'
            $lower = Join-Path $parent 'work'
            Add-LumennaTask 'the capital''s' -Profile $upper | Out-Null
            $first = Get-ServerIds
            Add-LumennaTask 'the small one''s' -Profile $lower | Out-Null
            $both = @(Get-ServerIds | Sort-Object)
            $both.Count | Should -Be 2
            $both | Should -Contain $first[0]
            # Two folders only where the file system tells them apart, as Linux's do.
            if (@(Get-ChildItem -LiteralPath $parent).Count -eq 2) {
                @(Get-LumennaTask -Profile $upper | ForEach-Object { $_.title }) | Should -Be @('the capital''s')
                @(Get-LumennaTask -Profile $lower | ForEach-Object { $_.title }) | Should -Be @('the small one''s')
            }
            @(Get-ServerIds | Sort-Object) | Should -Be $both
        } finally {
            Remove-Profile $parent
        }
    }

    It 'puts a task in a block and takes it out again, the day''s sittings down the pipeline' {
        $task = (Add-LumennaTask 'deep work on the draft').task.id
        Add-LumennaTask 'block Writing 9am to 10am every day' | Out-Null
        $block = @((Get-LumennaDay -Date tomorrow).blocks)[0].id
        $put = Add-LumennaSitting -Task $task -Block $block -Date tomorrow -Minutes 30
        $put.changed | Should -BeTrue
        $sittings = @((Get-LumennaDay -Date tomorrow).blocks | ForEach-Object { $_.assignments })
        $sittings.Count | Should -Be 1
        $sittings[0].planned_mins | Should -Be 30
        $sittings | Remove-LumennaSitting | Out-Null
        @((Get-LumennaDay -Date tomorrow).blocks | ForEach-Object { $_.assignments }).Count | Should -Be 0
        (Undo-LumennaChange).changed | Should -BeTrue
        @((Get-LumennaDay -Date tomorrow).blocks | ForEach-Object { $_.assignments }).Count | Should -Be 1
    }

    It 'times a sitting down the pipeline, and stops the timer running with no sitting given' {
        $task = (Add-LumennaTask 'deep work on the draft').task.id
        Add-LumennaTask 'block Writing 12am to 11:59pm every day' | Out-Null
        $block = @((Get-LumennaDay).blocks)[0].id
        Add-LumennaSitting -Task $task -Block $block -Minutes 30 | Out-Null
        $sittings = @((Get-LumennaDay).blocks | ForEach-Object { $_.assignments })
        ($sittings | Start-LumennaTimer).changed | Should -BeTrue
        (Get-LumennaTimer).running | Should -BeTrue
        ($sittings | Stop-LumennaTimer).changed | Should -BeTrue
        (Get-LumennaTimer).running | Should -BeFalse
        $sittings | Start-LumennaTimer | Out-Null
        (Stop-LumennaTimer).changed | Should -BeTrue
        (Get-LumennaTimer).running | Should -BeFalse
    }

    It 'runs any operation by its id, and lists every one with its cmdlet' {
        Invoke-LumennaOperation add_task @{ text = 'by its id' } | Out-Null
        @(Invoke-LumennaOperation list_tasks | ForEach-Object { $_.title }) | Should -Be @('by its id')
        $ops = @(Get-LumennaOperation)
        $ops.Count | Should -Be $table.Count
        (Get-LumennaOperation complete_task).cmdlet | Should -Be 'Complete-LumennaTask'
        (Get-LumennaOperation erase_task_permanently).cmdlet | Should -Be 'Remove-LumennaTask -Permanently'
    }

    It 'changes nothing through Invoke-LumennaOperation with -WhatIf, its own or a calling function''s' {
        $id = (Add-LumennaTask 'keep me').task.id
        Invoke-LumennaOperation trash_task @{ id = $id } -WhatIf | Should -BeNullOrEmpty
        function Clear-Old {
            [CmdletBinding(SupportsShouldProcess = $true)]
            param([switch] $Really)
            if ($Really) { return Invoke-LumennaOperation trash_task @{ id = $id } -WhatIf:$false }
            Invoke-LumennaOperation trash_task @{ id = $id }
            Invoke-LumennaOperation erase_everything_deleted @{ confirm = $true } -Confirm:$false
            # What only reads is run in a dry run too.
            Invoke-LumennaOperation list_tasks
        }
        @(Clear-Old -WhatIf | ForEach-Object { $_.id }) | Should -Be @($id)
        @(Get-LumennaTask | ForEach-Object { $_.id }) | Should -Be @($id)
        (Clear-Old -Really -WhatIf).changed | Should -BeTrue
        @(Get-LumennaTask -Filter deleted | ForEach-Object { $_.id }) | Should -Be @($id)
    }

    It 'asks before erasing through Invoke-LumennaOperation, and with -Confirm:$false or confirm among its arguments erases' {
        $first, $second, $third = @('one', 'two', 'three' | ForEach-Object { (Add-LumennaTask $_).task.id })
        # Trashing asks nothing where no one could answer, unless asked to.
        Invoke-Unattended "Invoke-LumennaOperation trash_task @{ id = '$first' } -Confirm"
        @(Get-LumennaTask).Count | Should -Be 3
        foreach ($id in $first, $second, $third) { Invoke-Unattended "Invoke-LumennaOperation trash_task @{ id = '$id' }" }
        @(Get-LumennaTask -Filter deleted).Count | Should -Be 3

        Invoke-Unattended "Invoke-LumennaOperation erase_task_permanently @{ id = '$first' }"
        Invoke-LumennaOperation erase_task_permanently @{ id = $first; confirm = $false } -Confirm:$false -ErrorAction SilentlyContinue | Out-Null
        @(Get-LumennaTask -Filter deleted).Count | Should -Be 3

        Invoke-Unattended "Invoke-LumennaOperation erase_task_permanently @{ id = '$first' } -Confirm:`$false"
        @(Get-LumennaTask -Filter deleted).Count | Should -Be 2
        Invoke-Unattended "Invoke-LumennaOperation erase_task_permanently @{ id = '$second'; confirm = `$true }"
        @(Get-LumennaTask -Filter deleted | ForEach-Object { $_.id }) | Should -Be @($third)
    }

    It 'gives a task and a block reminders, and takes them away down the pipeline' {
        $task = (Add-LumennaTask 'call the bank tomorrow at 3pm').task.id
        Add-LumennaTask 'block Writing 9am to 10am every day' | Out-Null
        (Get-LumennaTask | Add-LumennaReminder '30m before').changed | Should -BeTrue
        Add-LumennaReminder 'at end' -Block (Get-LumennaBlock).id | Out-Null
        $set = @(Get-LumennaReminder)
        $set[0].PSObject.TypeNames[0] | Should -Be 'Lumenna.Reminder'
        @($set | ForEach-Object { $_.about }) | Should -Be @('call the bank', 'Writing')
        @(Get-LumennaTask | Get-LumennaReminder | ForEach-Object { $_.words }) | Should -Be @('30 minutes before it is due')
        $set[0] | Set-LumennaReminder -When '1h before' | Out-Null
        $changed = @(Get-LumennaReminder)[0]
        @($changed.id, $changed.words) | Should -Be @($set[0].id, '1 hour before it is due')
        Set-LumennaReminder $set[0].id -Devices 'only Fridge' -ErrorAction SilentlyContinue -ErrorVariable refused | Out-Null
        $refused[0].Exception.Message | Should -BeLike '*no device here is called Fridge*'
        $set | Remove-LumennaReminder -WhatIf
        @(Get-LumennaReminder).Count | Should -Be 2
        $set | Remove-LumennaReminder | Out-Null
        @(Get-LumennaReminder).Count | Should -Be 0
    }

    It 'changes one day of a block or every day, cancels a day and brings it back' {
        Add-LumennaTask 'block Writing 9am to 10am every day' | Out-Null
        $block = (Get-LumennaBlock).id
        Set-LumennaBlock $block -At 2pm -ErrorAction SilentlyContinue -ErrorVariable refused | Should -BeNullOrEmpty
        $refused[0].Exception.Message | Should -BeLike '*say which day to change*'
        Set-LumennaBlock $block -At 2pm -Minutes 30 -Date tomorrow | Out-Null
        @((Get-LumennaDay -Date tomorrow).blocks)[0].start | Should -Be '14:00'
        Get-LumennaBlock | Set-LumennaBlock -At 10am -EveryDay | Out-Null
        @((Get-LumennaDay -Date 'in 2 days').blocks)[0].start | Should -Be '10:00'
        Get-LumennaBlock | Skip-LumennaBlockDay -Date 'in 2 days' | Out-Null
        @((Get-LumennaDay -Date 'in 2 days').blocks).Count | Should -Be 0
        Restore-LumennaBlockDay $block 'in 2 days' | Out-Null
        @((Get-LumennaDay -Date 'in 2 days').blocks).Count | Should -Be 1
    }

    It 'passes an array in an operation''s arguments as a list, however PowerShell wrapped it' {
        $id = (Add-LumennaTask 'sort the post').task.id
        # As a pipeline hands one over: an array wrapped as a PSObject.
        $labels = Write-Output -NoEnumerate @('home', 'post')
        Invoke-LumennaOperation edit_task @{ id = $id; labels = $labels } -WarningAction SilentlyContinue | Out-Null
        @((Get-LumennaTaskDetail $id).labels | Sort-Object) | Should -Be @('home', 'post')
    }

    It 'resolves a relative LUMENNA_PROFILE against PowerShell''s location, as -Profile is' {
        $parent = New-Profile
        $saved = $env:LUMENNA_PROFILE
        $process = [Environment]::CurrentDirectory
        Push-Location -LiteralPath $parent
        try {
            # The process stays elsewhere, where `lum` would have looked.
            [Environment]::CurrentDirectory = [IO.Path]::GetTempPath()
            $env:LUMENNA_PROFILE = 'relative'
            Add-LumennaTask 'found where PowerShell is' | Out-Null
            Test-Path -LiteralPath (Join-Path $parent 'relative') | Should -BeTrue
            @(Get-LumennaTask -Profile (Join-Path $parent 'relative') | ForEach-Object { $_.title }) | Should -Be @('found where PowerShell is')
        } finally {
            $env:LUMENNA_PROFILE = $saved
            [Environment]::CurrentDirectory = $process
            Pop-Location
            Remove-Profile $parent
        }
    }

    It 'completes the quick-add line, the filter language, projects and labels through lum' {
        Add-LumennaTask 'phone @calls' | Out-Null
        function Complete-Typed([string] $line) {
            @((TabExpansion2 -inputScript $line -cursorColumn $line.Length).CompletionMatches | ForEach-Object { $_.CompletionText })
        }
        Complete-Typed "Add-LumennaTask 'buy paper #In" | Should -Be @("'buy paper #Inbox'")
        Complete-Typed "Get-LumennaTask -Filter '@ca" | Should -Be @("'@calls'")
        Complete-Typed 'Set-LumennaTask x -Project In' | Should -Be @('Inbox')
        Complete-Typed 'Set-LumennaTask x -Labels work,ca' | Should -Be @('calls')
        Complete-Typed 'Invoke-LumennaOperation complete_t' | Should -Be @('complete_task')
    }
}

Describe 'One lum rpc for the module''s session' {
    BeforeEach {
        $env:LUMENNA_PROFILE = New-Profile
        $env:LUMENNA_BACKUP_DIR = Join-Path $env:LUMENNA_PROFILE 'backups'
    }

    AfterEach {
        Remove-Profile $env:LUMENNA_PROFILE
    }

    It 'answers every cmdlet from the one process' {
        & $module { Stop-LumennaServers }
        Add-LumennaTask 'one @calls' | Out-Null
        $first = Get-ServerIds
        $first.Count | Should -Be 1
        (Get-Process -Id $first[0]).ProcessName | Should -Be 'lum'
        Get-LumennaTask | Complete-LumennaTask | Out-Null
        Add-LumennaTask 'two' | Out-Null
        Get-LumennaDay | Out-Null
        Get-LumennaOperation | Out-Null
        Undo-LumennaChange | Out-Null
        Get-LumennaTask -Filter 'nothing-like-this' -ErrorAction SilentlyContinue | Out-Null
        $line = "Get-LumennaTask -Filter '@ca"
        (TabExpansion2 -inputScript $line -cursorColumn $line.Length).CompletionMatches.Count | Should -Be 1
        Get-ServerIds | Should -Be $first
    }

    It 'starts it again when it has stopped' {
        Add-LumennaTask 'before' | Out-Null
        $first = Get-ServerIds
        Stop-Process -Id $first[0] -Force
        Wait-Process -Id $first[0] -Timeout 10 -ErrorAction Ignore
        @(Get-LumennaTask | ForEach-Object { $_.title }) | Should -Be @('before')
        $again = Get-ServerIds
        $again.Count | Should -Be 1
        $again[0] | Should -Not -Be $first[0]
    }

    Context 'with a lum rpc that misbehaves' {
        BeforeEach {
            # A stand-in for `lum`, found where the module looks for it: a batch file on Windows,
            # a shell script elsewhere, each doing as a test's lines say.
            $script:fake = New-Profile
            Mock Find-Lum -ModuleName Lumenna { $env:LUMENNA_TEST_LUM }
            function New-FakeLum([string[]] $windows, [string[]] $unix) {
                if ([Environment]::OSVersion.Platform -eq 'Win32NT') {
                    $path = Join-Path $fake 'lum.cmd'
                    Set-Content -LiteralPath $path -Value (@('@echo off') + $windows) -Encoding Ascii
                } else {
                    $path = Join-Path $fake 'lum'
                    Set-Content -LiteralPath $path -Value (@('#!/bin/sh') + $unix) -Encoding Ascii
                    chmod +x $path
                }
                $env:LUMENNA_TEST_LUM = $path
            }
            $env:LUMENNA_TEST_SEEN = Join-Path $fake 'seen'
            & $module { Stop-LumennaServers }
        }

        AfterEach {
            & $module { $script:RequestTimeout = [TimeSpan]::FromSeconds(60) }
            Remove-Profile $fake
            Remove-Item Env:\LUMENNA_TEST_LUM, Env:\LUMENNA_TEST_SEEN -ErrorAction Ignore
        }

        It 'waits for an answer for a minute, then stops the server and says so' {
            (& $module { $script:RequestTimeout }).TotalSeconds | Should -Be 60
            New-FakeLum -windows 'ping -n 30 127.0.0.1 > nul' -unix 'exec sleep 30'
            & $module { $script:RequestTimeout = [TimeSpan]::FromSeconds(2) }
            $reply = & $module { Invoke-LumennaRpc -Method 'assist.list' }
            $reply.error.message | Should -Be 'lum rpc did not answer assist.list within 2 seconds, so it was stopped'
            @(Get-ServerIds).Count | Should -Be 0
        }

        It 'counts sending the request in the time it waits, so a server that reads nothing cannot hold it up' {
            New-FakeLum -windows 'ping -n 30 127.0.0.1 > nul' -unix 'exec sleep 30'
            & $module { $script:RequestTimeout = [TimeSpan]::FromSeconds(2) }
            $took = [System.Diagnostics.Stopwatch]::StartNew()
            # More than any pipe holds, so writing it cannot finish, and less than the 2 MB Windows
            # PowerShell's JSON may refuse.
            $errors = $null
            Add-LumennaTask ('x' * 1MB) -ErrorAction SilentlyContinue -ErrorVariable errors | Should -BeNullOrEmpty
            $took.Elapsed.TotalSeconds | Should -BeLessThan 15
            $errors[0].Exception.Message | Should -Be 'lum rpc did not answer assist within 2 seconds, so it was stopped'
            @(Get-ServerIds).Count | Should -Be 0
            Should -Invoke Find-Lum -ModuleName Lumenna -Times 1 -Exactly -Because 'a change it may have taken is not sent again'
            # The next request has a server of its own.
            & $module { $script:RequestTimeout = [TimeSpan]::FromSeconds(60) }
            $env:LUMENNA_TEST_LUM = $lum
            (Add-LumennaTask 'after it').changed | Should -BeTrue
            @(Get-LumennaTask | ForEach-Object { $_.title }) | Should -Be @('after it')
        }

        It 'says why a server stopped that never read the request' {
            New-FakeLum -windows 'echo no store here 1>&2' -unix 'echo no store here >&2'
            $reply = & $module { Invoke-LumennaRpc -Method 'assist.list' -Params @{ text = 'x' * 1MB } }
            $reply.error.message.Trim() | Should -Be 'lum rpc stopped: no store here'
            @(Get-ServerIds).Count | Should -Be 0
        }

        It 'does not send a request again when its server stops with it in hand' {
            # Takes the request in, notes it, and stops without answering.
            New-FakeLum -windows 'set /p request=', 'echo seen>> "%LUMENNA_TEST_SEEN%"' -unix 'read request', 'echo seen >> "$LUMENNA_TEST_SEEN"'
            $reply = & $module { Invoke-LumennaRpc -Method 'assist.list' }
            $reply.error.message | Should -BeLike 'lum rpc stopped*'
            @(Get-Content -LiteralPath $env:LUMENNA_TEST_SEEN).Count | Should -Be 1
            Should -Invoke Find-Lum -ModuleName Lumenna -Times 1 -Exactly
        }
    }

    It 'stops it when the module is removed' {
        Add-LumennaTask 'anything' | Out-Null
        $ids = Get-ServerIds
        $ids.Count | Should -Be 1
        Remove-Module Lumenna
        try {
            Get-Process -Id $ids[0] -ErrorAction Ignore | Should -BeNullOrEmpty
        } finally {
            $script:module = Import-Module $manifest -Force -PassThru
        }
    }
}

# Each operation of the assistant table (`lum assist --list`) as a cmdlet: the module's own
# naming, as App Intents' type names are Swift's. Everything else about a cmdlet (its help, its
# parameters and their types, -WhatIf and -Confirm) comes from the table, through
# Write-Operations.ps1.
#
#   Cmdlet      An approved verb and a noun.
#   Switch      Where one cmdlet runs two operations, the switch that picks this one.
#   Parameters  A parameter named otherwise than the table names it; the table's name stays
#               an alias.
@{
    list_tasks               = @{ Cmdlet = 'Get-LumennaTask'; Parameters = @{ query = 'Filter' } }
    search_tasks             = @{ Cmdlet = 'Search-LumennaTask' }
    show_task                = @{ Cmdlet = 'Get-LumennaTaskDetail' }
    day                      = @{ Cmdlet = 'Get-LumennaDay' }
    list_blocks              = @{ Cmdlet = 'Get-LumennaBlock' }
    list_upcoming            = @{ Cmdlet = 'Get-LumennaUpcoming' }
    list_period              = @{ Cmdlet = 'Get-LumennaPeriod' }
    list_projects            = @{ Cmdlet = 'Get-LumennaProject' }
    list_sections            = @{ Cmdlet = 'Get-LumennaSection' }
    list_labels              = @{ Cmdlet = 'Get-LumennaLabel' }
    list_filters             = @{ Cmdlet = 'Get-LumennaFilter' }
    list_calendars           = @{ Cmdlet = 'Get-LumennaCalendar' }
    list_calendar_events     = @{ Cmdlet = 'Get-LumennaCalendarEvent' }
    list_templates           = @{ Cmdlet = 'Get-LumennaTemplate' }
    list_reminders           = @{ Cmdlet = 'Get-LumennaReminder' }
    what_should_i_work_on    = @{ Cmdlet = 'Get-LumennaChoice' }
    propose_replan           = @{ Cmdlet = 'Get-LumennaReplan' }
    timer                    = @{ Cmdlet = 'Get-LumennaTimer' }
    report                   = @{ Cmdlet = 'Get-LumennaTimeReport' }
    look_ahead               = @{ Cmdlet = 'Get-LumennaForecast' }
    propose_day_plan         = @{ Cmdlet = 'Get-LumennaDayPlan' }
    add_task                 = @{ Cmdlet = 'Add-LumennaTask' }
    edit_task                = @{ Cmdlet = 'Set-LumennaTask' }
    complete_task            = @{ Cmdlet = 'Complete-LumennaTask' }
    uncomplete_task          = @{ Cmdlet = 'Undo-LumennaTaskCompletion' }
    trash_task               = @{ Cmdlet = 'Remove-LumennaTask' }
    erase_task_permanently   = @{ Cmdlet = 'Remove-LumennaTask'; Switch = 'Permanently' }
    erase_everything_deleted = @{ Cmdlet = 'Clear-LumennaTrash' }
    restore_task             = @{ Cmdlet = 'Restore-LumennaTask' }
    move_task                = @{ Cmdlet = 'Move-LumennaTask' }
    duplicate                = @{ Cmdlet = 'Copy-LumennaItem' }
    new_from_template        = @{ Cmdlet = 'New-LumennaItemFromTemplate' }
    save_template            = @{ Cmdlet = 'Save-LumennaTemplate' }
    rename_template          = @{ Cmdlet = 'Rename-LumennaTemplate' }
    delete_template          = @{ Cmdlet = 'Remove-LumennaTemplate' }
    show_calendar            = @{ Cmdlet = 'Set-LumennaCalendar' }
    show_calendars           = @{ Cmdlet = 'Show-LumennaCalendarSet' }
    add_section              = @{ Cmdlet = 'Add-LumennaSection' }
    edit_project             = @{ Cmdlet = 'Set-LumennaProject' }
    add_reminder             = @{ Cmdlet = 'Add-LumennaReminder' }
    edit_reminder            = @{ Cmdlet = 'Set-LumennaReminder' }
    remove_reminder          = @{ Cmdlet = 'Remove-LumennaReminder' }
    edit_block               = @{ Cmdlet = 'Set-LumennaBlock' }
    cancel_block_day         = @{ Cmdlet = 'Skip-LumennaBlockDay' }
    restore_block_day        = @{ Cmdlet = 'Restore-LumennaBlockDay' }
    assign                   = @{ Cmdlet = 'Add-LumennaSitting' }
    unassign                 = @{ Cmdlet = 'Remove-LumennaSitting'; Parameters = @{ assignment = 'Sitting' } }
    start_timer              = @{ Cmdlet = 'Start-LumennaTimer'; Parameters = @{ assignment = 'Sitting' } }
    pause_timer              = @{ Cmdlet = 'Suspend-LumennaTimer'; Parameters = @{ assignment = 'Sitting' } }
    stop_timer               = @{ Cmdlet = 'Stop-LumennaTimer'; Parameters = @{ assignment = 'Sitting' } }
    toggle_timer             = @{ Cmdlet = 'Switch-LumennaTimer' }
    start_on                 = @{ Cmdlet = 'Start-LumennaChoice' }
    apply_replan             = @{ Cmdlet = 'Approve-LumennaReplan' }
    apply_day_plan           = @{ Cmdlet = 'Approve-LumennaDayPlan' }
    review                   = @{ Cmdlet = 'Get-LumennaReview' }
    mark_reviewed            = @{ Cmdlet = 'Complete-LumennaProjectReview' }
    review_every             = @{ Cmdlet = 'Set-LumennaProjectReview' }
    check_in_energy          = @{ Cmdlet = 'Set-LumennaEnergy' }
    reconsider_task          = @{ Cmdlet = 'Resolve-LumennaTask' }
    undo                     = @{ Cmdlet = 'Undo-LumennaChange' }
    redo                     = @{ Cmdlet = 'Redo-LumennaChange' }
}

#Requires -Version 7
#Requires -Modules Microsoft.Graph.Authentication
<#
.SYNOPSIS
    Löscht vergangene Termine einer Buchungsseite endgültig (Aufbewahrungsfrist nach Datenschutzgesetz).
.DESCRIPTION
    Betrifft ALLE Termine der Buchungsseite, die vor der Frist endeten, auch von Hand erfasste.
    Zuerst mit -WhatIf ausführen und an einer Test-Seite prüfen, ob Bookings beim Löschen Mails verschickt.
    Vorher klären, ob gesetzliche Aufbewahrungspflichten bestehen.
    Kopien in Postfächern, Kalendern und Sicherungen bleiben bestehen.
.PARAMETER Days
    Termine löschen, die vor mehr als so vielen Tagen endeten.
.EXAMPLE
    ./Remove-OldAppointment.ps1 -BusinessId Termine@example.com -Days 90 -WhatIf
#>
[CmdletBinding(SupportsShouldProcess, ConfirmImpact = 'High')]
param(
    [Parameter(Mandatory)][string]$BusinessId,
    [Parameter(Mandatory)][ValidateRange(1, 3650)][int]$Days
)
$ErrorActionPreference = 'Stop'
$b = "https://graph.microsoft.com/v1.0/solutions/bookingBusinesses/$([uri]::EscapeDataString($BusinessId))"
Connect-MgGraph -Scopes 'BookingsAppointment.ReadWrite.All' -NoWelcome

$limit = [datetime]::UtcNow.AddDays(-$Days)
$old = [System.Collections.Generic.List[object]]::new()
$uri = "$b/appointments"
while ($uri) {
    $r = Invoke-MgGraphRequest -Uri $uri -OutputType PSObject
    foreach ($a in $r.value) {
        if ($a.endDateTime.timeZone -ne 'UTC') { Write-Warning "Termin $($a.id) übersprungen: Zeitzone $($a.endDateTime.timeZone)"; continue }
        $raw = $a.endDateTime.dateTime
        $end = if ($raw -is [datetime]) { $raw } else { [datetime]::Parse($raw, [cultureinfo]::InvariantCulture) }
        if ($end -lt $limit) { $old.Add([pscustomobject]@{ Id = $a.id; End = $end }) }
    }
    $uri = $r.PSObject.Properties['@odata.nextLink']?.Value
}
Write-Host "$($old.Count) Termine endeten vor dem $($limit.ToString('dd.MM.yyyy'))"
foreach ($a in $old) {
    if ($PSCmdlet.ShouldProcess("Termin vom $($a.End.ToString('dd.MM.yyyy HH:mm')) UTC", 'Endgültig löschen')) {
        $null = Invoke-MgGraphRequest -Method DELETE -Uri "$b/appointments/$([uri]::EscapeDataString($a.Id))"
    }
}

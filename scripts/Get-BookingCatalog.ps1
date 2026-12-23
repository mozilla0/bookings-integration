#Requires -Version 7
#Requires -Modules Microsoft.Graph.Authentication
<#
.SYNOPSIS
    Zeigt Buchungsseiten bzw. Dienste und Personen mit ihren IDs für infra/app.bicepparam.
.DESCRIPTION
    Liest nur. Anmeldung mit einem Konto, das eine Lizenz mit Bookings und Zugriff auf die Buchungsseite hat.
.EXAMPLE
    ./Get-BookingCatalog.ps1
.EXAMPLE
    ./Get-BookingCatalog.ps1 -BusinessId Termine@example.com
#>
[CmdletBinding()]
param([string]$BusinessId)
$ErrorActionPreference = 'Stop'
$base = 'https://graph.microsoft.com/v1.0/solutions/bookingBusinesses'
Connect-MgGraph -Scopes 'Bookings.Read.All' -NoWelcome

function Get-List([string]$Uri) {
    while ($Uri) {
        $r = Invoke-MgGraphRequest -Uri $Uri -OutputType PSObject
        $r.value
        $Uri = $r.PSObject.Properties['@odata.nextLink']?.Value
    }
}
if (-not $BusinessId) { Get-List $base | Select-Object id, displayName; return }
$b = "$base/$([uri]::EscapeDataString($BusinessId))"
Get-List "$b/services" | Select-Object @{ n = 'Art'; e = { 'Dienst' } }, id, displayName, @{ n = 'Info'; e = { $_.defaultDuration } }
Get-List "$b/staffMembers" | Select-Object @{ n = 'Art'; e = { 'Person' } }, id, displayName, @{ n = 'Info'; e = { $_.emailAddress } }

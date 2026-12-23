# bookings-integration

Zeigt freie Termine aus **Microsoft Bookings** auf der eigenen Website an und bucht sie, im Design der Website. Der Dienst läuft auf **Azure Container Apps** und meldet sich ausschliesslich mit einer **Managed Identity** an: kein Client-Secret, kein Zertifikat, kein Registry-Passwort.

![Beispiel einer Buchungsseite mit Kalender, freien Uhrzeiten und Formular für Name und E-Mail](docs/beispiel-buchung.png)

*Gestaltungsbeispiel mit erfundener Firma. Der Dienst liefert die Termine und bucht sie, das Aussehen bestimmt die eigene Website. Einen Kalender zum Einbauen gibt es in [`examples/kalender.html`](examples/kalender.html).*

```
Browser ──HTTPS──▶ Website (Formular)
   │
   └────HTTPS────▶ Container App ──Managed Identity──▶ Microsoft Graph ──▶ Bookings
```

Bookings verschickt Bestätigung und Erinnerungen wie bei einer normalen Buchung. Der Dienst selbst hat keine Datenbank und schreibt keine Personendaten auf die Festplatte oder ins Protokoll.

## Voraussetzungen

- Azure-Subscription im **gleichen Tenant** wie Bookings. Eine Managed Identity funktioniert nicht über Tenants hinweg.
- Eine Buchungsseite in Bookings mit mindestens einem Dienst. Maximale Teilnehmerzahl: **1**.
- Mindestens eine zugewiesene Person mit Postfach in **Exchange Online**. Das kann auch ein eigenes Postfach nur für die Buchungen sein, z. B. `termine@example.com` für einen Raum oder ein Gerät. Eine Person bedeutet: ein Termin pro Zeitfenster.
- Lizenz mit Bookings für dieses Postfach und für das Konto, das die Buchungsseite verwaltet.
- Rollen für die Einrichtung: `Owner` auf der Ressourcengruppe (wegen der Rollenzuweisung) und einmalig `Privileged Role Administrator` für die Graph-Rechte.
- Azure CLI und PowerShell 7 mit `Microsoft.Graph.Authentication`.

## Einrichten

Die Reihenfolge ist wichtig: Azure speichert Tokens der Managed Identity bis zu 24 Stunden. Startet der Dienst vor dem Erteilen der Rechte, fehlen sie womöglich so lange.

```bash
az provider register -n Microsoft.App
az provider register -n Microsoft.ContainerRegistry
az group create -n rg-bookings -l switzerlandnorth

# 1. Identität, Registry, Protokoll, Umgebung
az deployment group create -g rg-bookings -n base -f infra/base.bicep
az deployment group show -g rg-bookings -n base --query properties.outputs

# 2. Graph-Rechte erteilen (Wert identityPrincipalId von oben)
pwsh scripts/Grant-GraphPermission.ps1 -PrincipalId <identityPrincipalId>

# 3. Image in der eigenen Registry bauen
az acr build -r <registryName> -t bookings-integration:1.0.0 .

# 4. IDs nachschlagen und eintragen
pwsh scripts/Get-BookingCatalog.ps1
pwsh scripts/Get-BookingCatalog.ps1 -BusinessId Termine@example.com
cp infra/app.example.bicepparam infra/app.bicepparam   # ausfüllen

# 5. Dienst starten
az deployment group create -g rg-bookings -n app -p infra/app.bicepparam
```

Beim Start prüft sich der Dienst selbst. Das Ergebnis steht im Protokoll:

```bash
az containerapp logs show -g rg-bookings -n ca-bookings --follow
```

Für die Website gibt es zwei Vorlagen:

- `examples/kalender.html`: Block mit Kalender, Uhrzeiten und Formular zum Einfügen in eine bestehende Seite. Anzupassen sind `data-api`, `data-service` und die Farbe `--tb-farbe`.
- `examples/buchung.html`: schlichte Seite mit Auswahlliste.

Die Adresse der Website muss unter `origins` eingetragen sein. Verwendet die Website eine Content Security Policy, gehört die Adresse des Dienstes in `connect-src`.

Für eine eigene Adresse wie `termine.example.com` in der Container App eine benutzerdefinierte Domäne mit verwaltetem Zertifikat einrichten.

## Zugriff einschränken

Ohne weitere Angaben ist nur `/api/booking` und `/healthz` über HTTPS erreichbar, damit der Browser direkt buchen kann. Kann der Webserver Anfragen weiterleiten, muss der Dienst gar nicht öffentlich sein:

```
Browser ──▶ eigener Webserver ──▶ Container App (nur für dessen IP offen)
```

1. In `infra/app.bicepparam` die feste ausgehende Adresse des Webservers eintragen: `param allowedIps = ['203.0.113.10/32']`. Alle anderen weist Azure ab.
2. Weiterleitung einrichten, hier für nginx:

   ```nginx
   location = /api/booking {
     proxy_pass https://ca-bookings.<umgebung>.switzerlandnorth.azurecontainerapps.io;
     proxy_set_header Host ca-bookings.<umgebung>.switzerlandnorth.azurecontainerapps.io;
     proxy_set_header X-Forwarded-For $remote_addr;
     proxy_ssl_server_name on;
   }
   ```
3. In `examples/kalender.html` reicht dann `data-api="/api/booking"`.

Die Bremse zählt weiterhin pro Besucher, weil der Webserver dessen Adresse weitergibt. Die Website muss trotzdem unter `origins` stehen.

In Bookings die öffentliche Buchungsseite abschalten («No self-service»), sonst lässt sich der Dienst über deren Link umgehen. Danach eine Buchung samt Bestätigungsmail testen.

## Reines Cloud-Postfach in einer Hybrid-Umgebung

Der Dienst spricht nur mit Exchange Online. Am lokalen Exchange braucht es nichts, solange die Adressen dort nicht vorkommen. Am einfachsten geht das mit einer eigenen Subdomain, die nur in Exchange Online liegt:

1. `termine.example.com` im Microsoft-365-Tenant hinzufügen; MX und SPF zeigen auf Exchange Online, dazu DKIM.
2. Reines Cloud-Konto `buchung@termine.example.com` mit Lizenz für Exchange Online und Bookings anlegen, nicht mit Entra Connect synchronisieren.
3. Nur dieses Konto darf Buchungsseiten erstellen, und zwar in dieser Subdomain (Exchange Online PowerShell):

   ```powershell
   New-OwaMailboxPolicy -Name "Bookings"
   Set-OwaMailboxPolicy -Identity "Bookings" -BookingsMailboxCreationEnabled $true -BookingsMailboxDomain "termine.example.com"
   Set-CASMailbox -Identity buchung@termine.example.com -OwaMailboxPolicy "Bookings"
   # für alle anderen sperren
   Set-OwaMailboxPolicy -Identity "OwaMailboxPolicy-Default" -BookingsMailboxCreationEnabled $false
   ```
4. Mit diesem Konto die Buchungsseite erstellen und es als einzige Person eintragen.

Liegt die Adresse stattdessen in einer Domain, die der lokale Exchange selbst verwaltet, kennt dieser die Cloud-Postfächer nicht und weist Antworten ab. Dann braucht es dort Mailkontakte in einer nicht synchronisierten OU, für das Konto und für das Postfach der Buchungsseite.

## Einstellungen

`infra/app.bicep` setzt diese Umgebungsvariablen:

| Variable | Bedeutung | Standard |
|---|---|---|
| `BOOKING_BUSINESS_ID` | Buchungsseite, z. B. `Termine@example.com` | Pflicht |
| `BOOKING_SERVICES` | Dienste als `kurzname=ID` | Pflicht |
| `BOOKING_PRIVACY_URL` | Datenschutzerklärung (https) | Pflicht |
| `BOOKING_ORIGINS_<KURZNAME>`, `BOOKING_ORIGINS` | Websites, die buchen dürfen, pro Dienst bzw. für alle | keine |
| `BOOKING_OPTIONAL_FIELDS` | zusätzliche Angaben: `company`, `phone`, `note` | keine |
| `BOOKING_STAFF_IDS` | nur diese Personen | alle des Dienstes |
| `BOOKING_TIMEZONE` | Zeitzone der Buchungsseite (IANA) | `Europe/Zurich` |
| `BOOKING_LEAD_HOURS` | frühester Termin in Stunden (0–336) | 24 |
| `BOOKING_HORIZON_DAYS` | Termine für die nächsten Tage (1–90) | 21 |
| `BOOKING_MAX_PER_HOUR` | Buchungen pro Stunde über alle Besucher | 30 |
| `BOOKING_ENABLED` | `0` schaltet die Buchung aus | 1 |
| `TRUSTED_PROXIES` | Netze eigener Proxys vor dem Ingress, z. B. Application Gateway | keine |
| `LOG`, `LOG_FORMAT` | Protokollstufe, `json` | `info`, Text |

`AZURE_CLIENT_ID` wählt die Identität. `IDENTITY_ENDPOINT` und `IDENTITY_HEADER` setzt Azure selbst.

Der Dienst wertet Vorlaufzeit, Pufferzeiten und Buchungsregeln aus Bookings **nicht** aus. Es gelten die Einstellungen oben und die Verfügbarkeit, die Graph meldet.

## Schnittstelle

`GET /api/booking?service=beratung` liefert freie Termine (60 Sekunden zwischengespeichert). Bei nur einem Dienst geht es auch ohne `?service=`.

```json
{
  "service": { "key": "beratung", "name": "Beratung", "minutes": 30, "online": false, "description": null },
  "timeZone": "Europe/Zurich",
  "privacyUrl": "https://www.example.com/datenschutz",
  "optionalFields": [],
  "slots": [{ "start": "2027-01-11T08:30:00Z" }]
}
```

`POST /api/booking?service=beratung` bucht. `Origin` und `Content-Type: application/json` sind Pflicht.

```json
{ "start": "2027-01-11T08:30:00Z", "name": "Max Muster", "email": "max@example.com", "website": "" }
```

`website` ist eine Falle für Bots und muss leer bleiben. Fehler kommen als `{ "error": "…", "field": "email" }`:

| Status | Bedeutung |
|---|---|
| 400, 415 | Eingabe ungültig |
| 403 | Website nicht eingetragen |
| 404 | Dienst unbekannt oder Buchung ausgeschaltet |
| 409 | Termin inzwischen vergeben |
| 429 | Bremse |
| 502, 503 | Microsoft nicht erreichbar; der Text sagt, wenn unklar ist, ob gebucht wurde |

## Sicherheit und Datenschutz

- [SECURITY.md](SECURITY.md): eingebaute Schutzmassnahmen, bekannte Grenzen, Meldung von Lücken
- [DATENSCHUTZ.md](DATENSCHUTZ.md): Datenflüsse, Checkliste und Textvorlage nach Schweizer Datenschutzgesetz

## Betrieb

**Aktualisieren:** `az acr build …` mit neuer Version, `imageTag` anpassen, Schritt 5 wiederholen.

**Genau eine Instanz:** Buchungssperre und Bremse liegen im Arbeitsspeicher. `maxReplicas` deshalb nicht erhöhen. Ein Neustart setzt die Zähler zurück.

**Fehlersuche:** Das Programm kennt `check` (Selbsttest) und `catalog` (Buchungsseiten, Dienste, Personen).

## Entwicklung

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

Die Tests spielen den ganzen Ablauf gegen eine nachgebaute Managed Identity und ein nachgebautes Graph durch.

## Lizenz

[MIT](LICENSE)

# bookings-integration

Zeigt freie Termine aus **Microsoft Bookings** auf der eigenen Website an und bucht sie, im Design der Website. Der Dienst läuft auf **Azure Container Apps** und meldet sich ausschliesslich mit einer **Managed Identity** an: kein Client-Secret, kein Zertifikat, kein Registry-Passwort.

```
Browser ──HTTPS──▶ Website (Formular)
   │
   └────HTTPS────▶ Container App ──Managed Identity──▶ Microsoft Graph ──▶ Bookings
```

Bookings verschickt Bestätigung und Erinnerungen wie bei einer normalen Buchung. Der Dienst selbst hat keine Datenbank und schreibt keine Personendaten auf die Festplatte oder ins Protokoll.

## Voraussetzungen

- Azure-Subscription im **gleichen Tenant** wie Bookings. Eine Managed Identity funktioniert nicht über Tenants hinweg.
- Eine Buchungsseite in Bookings mit mindestens einem Dienst. Maximale Teilnehmerzahl: **1**.
- Mindestens eine zugewiesene Person mit Postfach in **Exchange Online**. Das kann auch ein eigenes Postfach nur für die Buchungen sein, z. B. `termine@example.com` für einen Raum oder Schalter. Eine Person bedeutet: ein Termin pro Zeitfenster.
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

`examples/buchung.html` ist ein schlichtes Formular als Vorlage für die Website. Für eine eigene Adresse wie `termine.example.com` in der Container App eine benutzerdefinierte Domäne mit verwaltetem Zertifikat einrichten.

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

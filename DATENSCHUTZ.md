# Datenschutz

Technische Grundlage für den Betrieb nach dem revidierten Schweizer Datenschutzgesetz (DSG, in Kraft seit 1. September 2023). Das ist keine Rechtsberatung: Verantwortlich ist, wer den Dienst betreibt. **Kantone und Gemeinden** unterstehen in der Regel dem kantonalen Datenschutzrecht statt dem DSG; dort zuerst die kantonale Datenschutzstelle beiziehen.

## Welche Daten wohin gehen

| Daten | Zweck | Ort | Dauer |
|---|---|---|---|
| Name, E-Mail | Termin und Bestätigung | Microsoft Bookings / Exchange Online | bis zum Löschen, siehe unten |
| Firma, Telefon, Bemerkung | nur wenn freigegeben | wie oben | wie oben |
| IP- und E-Mail-Adresse als Prüfsumme | Schutz vor Missbrauch | Arbeitsspeicher | höchstens gut 24 Stunden, weg bei Neustart |
| Dienst, Zeitpunkt und ID des Termins | Nachvollziehbarkeit | Log Analytics | 30 Tage (`logRetentionDays`) |

Name, E-Mail- und IP-Adresse schreibt der Dienst nicht ins Protokoll. Er setzt keine Cookies und bindet nichts von Dritten ein.

## Was der Dienst abdeckt

- **Datenminimierung und datenschutzfreundliche Voreinstellung (Art. 6 und 7 DSG):** Standard sind nur Name und E-Mail. Nicht freigegebene Felder verwirft der Dienst, bevor er sie weitergibt.
- **Information (Art. 19 DSG):** Ohne `BOOKING_PRIVACY_URL` nimmt der Dienst keine Buchungen an. Das Beispielformular zeigt den Link vor dem Absenden.
- **Datensicherheit (Art. 8 DSG):** siehe [SECURITY.md](SECURITY.md).

## Was der Betreiber erledigen muss

- [ ] Datenschutzerklärung ergänzen (Vorlage unten)
- [ ] Vertrag zur Auftragsbearbeitung mit Microsoft prüfen (Art. 9 DSG)
- [ ] Datenstandort des Microsoft-365-Tenants prüfen: Admin Center → Einstellungen → Organisationseinstellungen → Organisationsprofil. Die Azure-Region des Dienstes sagt darüber nichts aus.
- [ ] Mögliche Zugriffe aus dem Ausland beurteilen (Art. 16 und 17 DSG)
- [ ] Bearbeitung ins Verzeichnis aufnehmen, sofern Pflicht (Art. 12 DSG)
- [ ] Bei hohem Risiko eine Datenschutz-Folgenabschätzung machen (Art. 22 DSG). Das kann schon der Name eines Dienstes auslösen, wenn er auf Gesundheit oder Sozialhilfe schliessen lässt.
- [ ] Neutrale Dienstnamen wählen, denn sie stehen in E-Mails und Kalendern
- [ ] Löschfrist festlegen und umsetzen: `scripts/Remove-OldAppointment.ps1`, zuerst mit `-WhatIf`
- [ ] Kundenliste in Bookings regelmässig bereinigen; das Script löscht nur Termine
- [ ] Ablauf für Auskunft (Art. 25 DSG), Löschung und Meldung von Verletzungen (Art. 24 DSG) festlegen
- [ ] Zugriff auf Buchungsseite und Postfach auf die nötigen Personen beschränken

## Textvorlage für die Datenschutzerklärung

> **Online-Terminbuchung.** Wenn Sie einen Termin buchen, bearbeiten wir Ihren Namen, Ihre E-Mail-Adresse, den gewählten Termin [und Ihre freiwilligen Angaben], um den Termin zu vereinbaren, zu bestätigen und durchzuführen. Dafür nutzen wir Microsoft Bookings und Microsoft Azure; Microsoft bearbeitet die Daten in unserem Auftrag. Gespeichert werden sie in [LAND/REGION]. Zugriffe aus weiteren Ländern [LÄNDER, GARANTIEN] sind möglich. Zum Schutz vor Missbrauch verarbeiten wir Ihre IP-Adresse kurzzeitig. Wir löschen Termine [ANZAHL] Tage nach dem Termin. Verantwortlich ist [NAME, ADRESSE, KONTAKT]. Sie können Auskunft über Ihre Daten sowie deren Berichtigung oder Löschung verlangen.

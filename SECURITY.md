# Sicherheit

## Lücke melden

Bitte nicht als öffentliches Issue, sondern über **Security → Report a vulnerability** in diesem Repo.

## Eingebaute Massnahmen

**Anmeldung**
- Nur Managed Identity. Es gibt kein Secret, das abfliessen oder ablaufen könnte, auch nicht für die Registry.
- Zwei Graph-Rechte: `Bookings.Read.All` und `BookingsAppointment.ReadWrite.All`.

**Schnittstelle**
- Buchen nur mit eingetragener Herkunft (`Origin`) und `application/json`, keine Platzhalter.
- Bremse: pro IP-Adresse 60 Abfragen in 10 Minuten, 40 Versuche und 8 Buchungen pro Stunde. Pro E-Mail-Adresse 3 Buchungen pro Tag. Über alle Besucher 30 Buchungen pro Stunde.
- Bot-Falle über ein verstecktes Feld.
- Als Besucheradresse zählt nur der Eintrag, den der Azure-Ingress selbst anhängt. Gefälschte `X-Forwarded-For` bleiben wirkungslos.
- Buchungen laufen nacheinander, mit frischer Prüfung und Sperre. So wird dieselbe Zeit nicht doppelt vergeben, auch wenn Graph sie noch kurz als frei meldet.
- Eingaben sind in der Länge begrenzt, Steuerzeichen werden entfernt, Anfragen dürfen höchstens 16 KB gross sein.
- IDs von Personen und Fehlermeldungen von Microsoft gehen nicht nach aussen.
- HSTS, `nosniff`, restriktive Content Security Policy.

**Betrieb**
- Container ohne Shell, als Benutzer ohne Rechte. Ingress nur mit HTTPS.
- Registry ohne Admin-Konto, Log Analytics ohne lokale Schlüssel.
- CI prüft Abhängigkeiten auf bekannte Lücken, Dependabot schlägt Aktualisierungen vor.

## Bekannte Grenzen

- **Reichweite der Rechte:** Die Graph-Rechte gelten für alle Buchungsseiten im Tenant. Wer den Container übernimmt, kann dort Termine lesen und ändern. Zugriff auf Ressourcengruppe und Registry deshalb eng halten.
- **`Origin` ist keine Anmeldung:** Ein Programm ausserhalb des Browsers kann die Kopfzeile fälschen. Dagegen wirken nur die Bremsen. Bei Missbrauch eine Web Application Firewall oder ein selbst betriebenes CAPTCHA davorstellen; Dienste wie reCAPTCHA geben Daten an Dritte weiter.
- **Fremde E-Mail-Adressen:** Wer bucht, kann eine fremde Adresse angeben; diese Person erhält dann eine Bestätigung. Die Bremsen begrenzen das, verhindern es aber nicht.
- **Zähler im Arbeitsspeicher:** Ein Neustart setzt sie zurück.
- **Termine ausserhalb des Dienstes:** Die Sperre gilt nur für Buchungen über diesen Dienst. Wer gleichzeitig direkt in Bookings oder Outlook einträgt, kann sich in einem kurzen Moment überschneiden.

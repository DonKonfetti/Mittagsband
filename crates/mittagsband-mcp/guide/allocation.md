# Verteilen

Eine Verteilung gibt jedem Teilnehmer an jedem Tag der Periode einen Platz. Sie rechnet im Hintergrund, standardmäßig bis zu 60 Sekunden, und speichert ihr Ergebnis selbst. Wonach sie sich richtet, steht im Thema `scoring`.

## Ablauf

1. Nur verteilen, wenn der Benutzer das möchte. Vorher `analyze_period`: Mit einem Engpass startet nichts. Fehlende Wünsche nur nennen; sie verhindern keine Verteilung.
2. `start_allocation` mit der aktuellen `revision`. Die Antwort kommt sofort und nennt `job_id`.
3. `get_job` mit `wait_seconds: 25`, bis `status` nicht mehr `running` ist. Dazwischen nichts an der Planung ändern: Das Ergebnis passt sonst nicht mehr und wird mit `conflict` verworfen.
4. Kennzahlen mit `get_results` und `view: "summary"` nennen, dazu ob das Ergebnis als bestes bewiesen ist, siehe Thema `results`.

Lass `time_budget_seconds` weg, wenn der Benutzer nichts zur Rechenzeit sagt. Die Angabe gilt nur für diesen Lauf. Mehr Zeit lohnt sich nach `time_limit` oder wenn `feasible` nicht genügt.

## Zustände

| `status` | Bedeutung |
| --- | --- |
| `running` | rechnet oder speichert gerade |
| `canceling` | Abbruch verlangt; endet am nächsten Prüfpunkt, meist sofort |
| `saved` | gespeichert; `result` nennt Güte, Zuteilungen und neue `revision` |
| `canceled` | abgebrochen, nichts gespeichert |
| `failed` | nichts gespeichert; `error` nennt den Grund |
| `unclear` | noch nicht feststellbar, ob gespeichert wurde; noch einmal mit `get_job` abfragen |

Außer bei `saved` und `unclear` bleibt ein bisheriges Ergebnis unverändert. `result.status` ist `optimal`, wenn das Ergebnis als bestes bewiesen ist, sonst `feasible`; mit `timed_out` war die Zeit abgelaufen. Auch dann ist die Verteilung vollständig und zulässig.

`result.stale_periods` nennt spätere Perioden, deren Verteilung nun veraltet ist, weil sie frühere Ergebnisse ausgleicht. Sage dem Benutzer, dass sie neu verteilt werden müssen, und zwar in zeitlicher Reihenfolge.

## Ein Ergebnis ersetzen

Hat die Periode schon ein Ergebnis, auch ein veraltetes, meldet `start_allocation` `result_exists`. Dann:

1. `get_results` mit `view: "replacement"`: Zahl der Zuteilungen, die ersetzt werden, spätere Verteilungen, die veralten können, und die Schüler, die dabei gelöscht werden. Das sind Schüler, die nur noch in diesem alten Ergebnis vorkommen.
2. Dem Benutzer alles davon nennen, auch die Namen, und fragen. Hat er dem Ersetzen dieser Periode schon zugestimmt und wird kein Schüler gelöscht, genügt das.
3. `replace_allocation` mit dem Namen der Periode und beiden Zahlen. Vorher entsteht eine Sicherung; ihr Pfad steht in `backup`. `prepare_restore` holt daraus den alten Stand zurück.

Das alte Ergebnis bleibt, bis das neue gespeichert ist. Dein Programm fragt den Benutzer womöglich selbst noch einmal. Lehnt er oder das Programm ab, versuche keinen anderen Weg.

## Abbrechen

- `cancel_job` bricht nur auf Wunsch des Benutzers ab. War das Ergebnis schon gespeichert, bleibt es, und `status` ist `saved`.
- Es läuft immer nur eine Verteilung. Ein weiterer Start meldet `allocation_running` und nennt ihre `job_id`, auch solange sie noch abbricht.
- Endet die Verbindung zu diesem Server, bricht die Verteilung ebenfalls ab. Beende das Gespräch deshalb nicht, solange `running` gilt.

## Wenn etwas verloren geht

- Kam auf den Start keine Antwort, denselben Aufruf mit denselben Angaben wiederholen: Läuft die Verteilung schon oder ist sie gespeichert, kommt derselbe Auftrag zurück.
- Fehlt die `job_id`, nennt `get_overview` eine laufende Verteilung unter `allocation_job`.
- `job_unknown` heißt: Der Server wurde neu gestartet. Ob es ein Ergebnis gibt, zeigt `get_overview`.

## Beispiele

Eine Periode verteilen. `cancel_job` kommt hier zu spät, das Ergebnis bleibt:

```text zwei-perioden
start_allocation {"base_revision": "<revision>", "period_id": "current"}
→ {"status": "running", "period_id": "current", "time_budget_seconds": 60}

get_job {"job_id": "<job_id>", "wait_seconds": 25}
→ {"status": "saved", "result": {"status": "optimal", "timed_out": false, "allocations": 4, "deleted_students": 0, "stale_periods": []}}

cancel_job {"job_id": "<job_id>"}
→ {"status": "saved", "result": {"allocations": 4}}

get_results {"period_id": "current", "view": "summary"}
→ {"result_state": "valid", "status": "optimal", "statistics": {"students": 2, "students_without_fulfilled_wish": 0}}
```

Eine gespeicherte Verteilung ersetzen:

```text zwei-perioden
get_results {"period_id": "previous", "view": "replacement"}
→ {"period_name": "Beispiel-Vorperiode", "allocations": 4, "deleted_students": 0}

replace_allocation {"base_revision": "<revision>", "period_id": "previous", "period_name": "Beispiel-Vorperiode", "expected_allocations": 4, "expected_deleted_students": 0}
→ {"status": "running", "period_id": "previous"}

get_job {"job_id": "<job_id>", "wait_seconds": 25}
→ {"status": "saved", "result": {"allocations": 4}}
```

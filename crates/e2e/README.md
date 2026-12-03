# drivereloaded-e2e

Nur Tests: spielen Abläufe über mehrere Dienste durch, z. B. die OAuth-Anmeldung eines claude.ai-Connectors gegen den echten Server und den MCP-Fernzugriff.

Die Crate nutzt `drivereloaded-core` direkt (nur als dev-dependency), um eine Web-Sitzung anzulegen: Passkeys lassen sich ohne Browser nicht bedienen. Laufzeitcode darf das weiterhin nicht, dort gilt „nur `server` → `core`“.

Vor jedem Lauf das Server-Binary neu bauen, sonst testet der E2E gegen ein altes Binary in `target/debug` und bleibt trotzdem grün:

```
cargo build -p drivereloaded-server
cargo test -p drivereloaded-e2e
```

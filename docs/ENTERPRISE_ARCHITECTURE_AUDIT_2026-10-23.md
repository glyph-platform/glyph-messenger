# Glyph: архитектурный аудит и программа Enterprise-трансформации

Дата: 23 октября 2026. База: `8be0a0e7c72c8ceb8128c546197f6fc5871d5409` **плюс незакоммиченные изменения рабочего дерева** на момент проверки. Номера строк относятся к этому срезу.

Проверены десять crates, manifest/lockfile, два GitHub Actions workflow и существующие архитектурные документы. Анализ включает пути вызовов, границы транзакций, обработку ошибок и реализованные тесты. Эксплуатация уязвимостей, нагрузочный прогон, внешний pentest и проверка GitHub organization settings не выполнялись. Последствия ниже обоснованы кодом; отсутствие контроля означает отсутствие в проверенном репозитории, а не утверждение о неизвестной внешней инфраструктуре.

**Вердикт: NO-GO для эксплуатации как доверенного Enterprise-мессенджера.** Это инженерная оценка по сформулированным ниже критериям приемки. Универсального сертификата «Tier-1 Enterprise» нет; соответствие конкретному регламенту требует отдельной контрольной матрицы, области применения и доказательств.

Обозначения: **P0** — блокер выпуска/допуска к доверенным данным; **P1** — обязательное исправление до Enterprise GA; **P2** — развитие после закрытия базовых рисков. P0 не означает, что каждый сценарий воспроизведен эксплуатационным тестом.

Существующий [ROADMAP.md](ROADMAP.md) сохранен и дополнен. Его старые Phase 1–5 далее называются **Product P1–P5**, новые фазы трансформации — **E1–E3**. Детальная очередь и зависимости находятся в дополнении к roadmap.

## 1. Executive Summary: пять блокеров

| Блокер | Доказательство | Последствие | Обязательное решение |
|---|---|---|---|
| **P0: нарушена граница конфиденциальности и доступа** | `glyph-core/src/session.rs:1155–1183`: cloud Chat без MLS сериализуется в `ciphertext`; `glyph-server/src/protocol.rs:95–109`: push всем подписчикам, кроме sender | Посторонний подписчик может получить plaintext cloud-сообщения при отсутствии MLS; даже при MLS раскрываются чужие ciphertext/метаданные | Fail closed для application payload; авторизация read/write/subscribe по членству и политике; запрет cross-chat fanout |
| **P0: подтверждение не означает сохранение** | `glyph-sync/src/client.rs:333–337,353–355`: cursor до ingestion; `session.rs:984–1009`: receipt после failed commit; `session.rs:225–233` и `glyph-net/src/dm.rs:67–70`: outbox ack после volatile enqueue | Тихая потеря сообщений при crash, disk full, gap push или сбое writer; UI показывает ложный успех | Durable inbox/outbox, атомарные бизнесоперации, непрерывный applied cursor, durable ACK и идемпотентность |
| **P0: управление может заблокировать само себя** | `session.rs:193–214` ждет команды Node; `glyph-net/src/node.rs:331–336` публикует Error в bounded events до ответа oneshot | При заполнении events core ждет Node, Node ждет core; shutdown идет по заблокированному пути | Независимый completion path, bounded workers, deadlines, cancellation, bulkheads |
| **P0: обновление способно установить недоверенный или смешанный релиз** | `glyph/src/updater.rs:424–445,827–850`: checksum из того же release; `:752–797`: exe, затем DLL, без общей транзакции; release workflow не зависит от CI | Компрометация release publisher позволяет подменить код; частичная установка оставляет неработоспособный клиент | Независимая проверка подписанного manifest, immutable candidate, exact-SHA CI gate, versioned install + recovery/rollback |
| **P1, блокер Enterprise GA: эксплуатационный контур не подтвержден** | `glyph-server/src/main.rs:23–82`, `glyph-server/src/db.rs:97–119`, `glyph/src/main.rs:151–163`; нет исполняемых HA/DR/OTel/migration gates | Один server redb/локальный диск — единая область отказа; нет измеренных RTO/RPO, управляемого draining и сквозной диагностики | HA stateful storage для server, probes, supervised lifecycle, OTel/audit, versioned migrations, restore/failover drills |

Главная ошибка старой приоритизации — продвижение UI/FTS/plugins впереди доказанной конфиденциальности, корректной доставки и восстановления. Оптимизация кадров не компенсирует утечку или потерю подтвержденного сообщения.

## 2. Детальный разбор по категориям

### 2.1. Архитектурный стиль, связность и изоляция

**AS-IS.** Это модульный workspace с полезным техническим разделением protocol/crypto/store/net/media/sync/core, но bounded contexts пока не обеспечены границами API. `Session/RunState` объединяет identity, MLS, storage, cloud/P2P delivery, calls, files и UI events (`glyph-core/src/session.rs:23–214`). Один async loop последовательно ожидает и сетевые, и прикладные операции. Это общая область задержек и отказов.

`docs/ARCHITECTURE.md` обещает, что UI работает только с core. Фактически `glyph/Cargo.toml:17–21` содержит прямые зависимости net/media/sync, core переэкспортирует конкретный `Store` (`glyph-core/src/lib.rs:31–35`), а UI хранит его вместе с навигацией, entities и transport sender (`glyph/src/app/mvi/store.rs:15–49`). Главное нарушение — конкретные storage/network типы и функции доступны через границу, которая должна задавать прикладные контракты. Само наличие зависимости не доказывает ошибку; здесь она подтверждается вызовами БД в UI.

Три владельца копий истории — `AppState.messages`, `ChatRoomState.messages` и БД. `state.rs:378–405,1485–1508,1574–1587` обновляет их через разные пути; reducer также добавляет `IncomingMessage` (`mvi/reducer.rs:309`). На GPUI thread выполняются синхронные requery и полные списки чатов; `Store::chats` сканирует/сортирует все записи (`glyph-store/src/store.rs:203–216`). Это незавершенный переход к SSOT, уже правильно описанный в `DATA_ARCHITECTURE.md`.

**TO-BE: modular monolith с ports/adapters на клиенте; отдельно масштабируемый server delivery plane.** Крупная переработка обязательна. Выделение десятка сетевых микросервисов без границ данных добавит распределенные отказы. Сначала изолировать модель, порты, ownership и транзакции; процесс выделять при наличии отдельного SLA, профиля нагрузки или требований изоляции.

| Bounded Context | Владеет состоянием/инвариантами | Публичная граница | Масштабирование/изоляция |
|---|---|---|---|
| Identity & Device Trust | Проверенные device credentials, pairing/revocation, policy bindings | `IdentityService`, `KeyStore`, `AuthorizationPort` | Отдельная server control plane при корпоративном режиме; ключи клиента остаются локальными |
| Secure Messaging | Чаты, membership, message identity, delivery FSM, MLS epoch | `MessagingCommands`, `MessageQueries`, `CryptoSessionPort` | Один упорядоченный writer на MLS group; параллелизм по независимым чатам |
| Delivery & Sync | Durable inbox/outbox, retry schedule, sequence/gap reconciliation | `DeliveryTransport`, `InboxRepository`, `DeliverySupervisor` | Stateless QUIC gateways + partitioned delivery workers; порядок в пределах chat |
| Media & Calls | Call lifecycle, capture/codec/playout, адаптация качества | `CallService`, `MediaDevicePort`, `MediaFault` | Собственные очереди, CPU/memory budgets; медиа не блокирует persistence сообщений |
| Attachment Storage | Проверенный CAS, quotas, encrypted objects, GC | `AttachmentRepository`, capability-based download | Server object storage; отдельные I/O workers; raw bytes не идут через app event bus |
| Desktop Features | View lifecycle, drafts, selection, query snapshots | Feature models/commands; read-only query subscriptions | Feature crates по capability, app shell только композиция |
| Release & Operations | Проверка release, installer journal, health, deployment policy | `ReleaseVerifier`, `InstallBackend`, `LifecycleSupervisor` | One-shot installer отдельно от запущенного desktop; server operations отдельно от public QUIC |

**Удалить/переработать:** бизнесветвления из root view и общего Session loop; публичный доступ UI к writer Store; дублирующие updates persistent state через `AppEvent` и `StoreEvent`; зависимость reusable UI от domain. Оставить pure MVI reducer для transient intent/state, feature entities для жизненного цикла представления и ограниченный cache навигации. GPUI Kit Coding Guides требуют capability seams и узкого владельца состояния; миграция UI framework сама по себе не является исправлением P0.

Ввести read ports с cursor pagination, cancellation и versioned snapshot. `StoreEvent` — только invalidation после commit, не durable integration event. Requery выполнять вне render/UI thread; `Lagged` означает resync, не остановку подписки. Не объявлять полный event sourcing обязательным: достаточно транзакционных command/inbox/outbox и наблюдаемых проекций.

### 2.2. Надежность, транзакции и graceful shutdown

**R1 / P0 — потеря между message, MLS state и outbox.** `send_text` пишет сообщение (`session.rs:871`), а durable outbox появляется после ошибки отправки (`:1582–1587`). Crash между этими действиями оставит Pending без задания. При flush удаление outbox следует за `send_direct` (`:225–233`), хотя `dm.send` может лишь enqueue bytes в память (`glyph-net/src/dm.rs:67–70`). Нужно сохранять message, неизменяемые encrypted bytes, MLS state transition и delivery intent в одной recoverable unit-of-work. При retry отправлять те же bytes/operation ID; повторное шифрование без учета MLS state недопустимо.

**R2 / P0 — ранний cursor и ложный receipt.** Sync двигает cursor до передачи envelope в core (`client.rs:333–337,350–355,370–374`), а результат `ingest_mls` игнорируется (`session.rs:263`). `handle_incoming_chat` после failed insert продолжает UI/Delivered/Read (`:984–1009`). Crash/ошибка decrypt либо storage заставляет следующую синхронизацию пропустить непримененные записи. `Lagged` на server push просто пропускается (`protocol.rs:114–119`), а новый seq принимается без проверки gap. Ввести durable received inbox, separate received/applied positions и продвижение **непрерывного** applied cursor только после domain commit. Gap запускает catch-up. Повтор уже принятого сообщения должен повторить сохраненный ACK: текущий ранний return (`session.rs:971–972`) этого не делает.

**R3 / P0 — циклическое ожидание.** Node events cap256 (`node.rs:44`), core ждет oneshot (`node.rs:177–183`), command loop на ошибке сначала ждет events capacity и лишь потом отвечает (`:331–336`). Ответ request не должен зависеть от диагностического consumer. Изолировать peer workers, deadline каждого request, приоритетный lifecycle control и отдельный completion channel.

**R4 / P1 — потеря реактивности при перегрузке.** Broadcast cap1024 (`store.rs:37`), bridge `while let Ok` (`session.rs:130–134`) завершится навсегда на `RecvError::Lagged`. Обработать lag отдельно: счетчик, resubscribe/requery snapshot, version check. Медленный UI не должен останавливать ingestion; invalidations объединять, durable события читать из журнала/outbox.

**R5 / P1 — ограничения не покрывают общий объем работы.** Blob semaphore=4, но acquire стоит внутри уже spawned задач (`node.rs:326,373–374,391–392,409–410`). Число ожидающих tasks/Vec не ограничено; permit удерживается и при публикации события. Ввести admission до spawn, отдельные bounded metadata/data queues, byte budgets, per-peer/global quotas, paged outbox и fair scheduling. Аналогично ограничить server connections/streams до spawn (`glyph-server/src/protocol.rs:215–228`). Transport frame limit не ограничивает суммарную память/диск/CPU.

**R6 / P1 — retry и status FSM.** Retry outbox идет каждые 10 секунд (`session.rs:188–194`), peers обрабатываются последовательно (`:238–243`). Независимые delivery timers (`:882–951`) не имеют attempt generation; `set_message_status` безусловно пишет значение (`store.rs:527–551`). Старый timer может повредить статус новой попытки или перезаписать поздний receipt. Ввести persisted `attempt_id`, CAS transitions, `attempt_count`, `next_attempt_at`, deadline и terminal result. Delivered/Read не понижаются старым timeout.

Политика устойчивости: full jitter `delay = random(0, min(cap, base * 2^attempt))`, лимит попыток/времени, retry только transient/idempotent операций. Auth/validation/crypto failures не ретраить автоматически. Circuit breaker на remote dependency с Closed/Open/HalfOpen и ограниченными probe; отдельные bulkheads для peers, sync, files, updates. На overload — явный `Overloaded`/retry-after и сохранение draft, не потеря команды. На offline — durable pending с видимым статусом. Fallback relay допустим при сохранении identity/encryption policy; plaintext fallback запрещен.

**R7 / P1 — shutdown не является завершением.** Core/sync/store bridge handles теряются (`session.rs:124,130,136`); core после enqueue shutdown выходит (`:207–209`; `node.rs:310–311`). Desktop `QuitApp` сразу вызывает `cx.quit()` (`state.rs:599–601`); Tokio живет в parked thread (`main.rs:157–163`). Server ждет Ctrl-C и игнорирует shutdown error (`server/main.rs:80–82`), явного SIGTERM/drain/join нет. Ввести supervisor, `CancellationToken`, tracked tasks, `shutdown(deadline) -> ShutdownReport`. Порядок: readiness=false → reject new commands → persist pending work → stop calls/capture/FFmpeg → drain in-flight commits → close transports → join → flush audit/telemetry. При deadline незавершенная работа остается recoverable, не объявляется Delivered. После crash выполнить inbox/outbox/installer recovery до readiness.

**R8 / P1 — silent media failure.** `CallConnected` идет до `pump_media` (`glyph-net/src/call.rs:343–346`), codec errors превращаются в `.ok()` (`call/media.rs:55–58`); audio thread failure/нет устройств дают warning без domain fault (`:427–447`); monitor может закончиться с `Ok(())` (`glyph-media/src/device/session.rs:181–213`). Нужен `Starting → Ready | Degraded | Failed`, readiness ACK от media worker, typed `MediaFault`, ограниченный restart и видимое состояние отказа.

Typed `CoreError/StoreError/ProtocolError` уже есть. Усилить их стабильными категориями `Unauthorized`, `InvalidContract`, `Conflict`, `TransientTransport`, `StorageUnavailable`, `CryptoStateInvalid`, `Overloaded`, `Cancelled`; сохранять source chain и operation ID. `anyhow` допустим на process composition boundary. Удалять прежде всего проглатывание **критических** ошибок; best-effort telemetry/устаревший media frame могут иметь явную drop policy с метрикой.

### 2.3. Observability, health и audit

Есть `tracing` с полями и panic hook, но это не сквозной telemetry contract. Entry points используют обычный `fmt` (`glyph/src/main.rs:106`, `glyph-server/src/main.rs:16`); в workspace не найдены OTel exporter, trace carrier, operational metrics, audit sink и component probes. `SyncClient::check_health` (`client.rs:176`) проверяет Ping/Pong, а server объявляет online после проигнорированного online timeout (`server/main.rs:47,73`).

Ввести `OperationContext { operation_id, correlation_id, trace_context, deadline, cancellation }` на command/query/worker границах. Отдельный `VerifiedPrincipal` создается только authentication adapter; trace context не дает полномочий. `tracing` spans связать с OpenTelemetry; instrument async tasks с восстановлением context, persisted retries — через link на исходную операцию. QUIC/Cap'n Proto требуют явного versioned metadata carrier: библиотека HTTP instrumentation его не добавит.

**Сигналы:** JSON logs с service/version/component/operation/result/error_code/trace_id/span_id; metrics latency/errors/queue depth+age/lag/retry/drop/DB commit failures/active tasks; traces command→encrypt→commit→transport→server durable accept→recipient apply. Не ставить chat/user/message IDs labels метрик: cardinality и privacy. Для логов/trace — минимальные псевдонимизированные идентификаторы по retention policy. Plaintext, ключи, токены, полные tickets и списки участников не экспортируются. Входящие внешние trace headers валидировать/ограничивать; baggage не использовать для PII или authorization.

**Server probes:** startup подтверждает schema/recovery/key access; readiness — возможность безопасно принимать durable операции, policy/critical storage доступны, нет draining; liveness — progress watchdog/runtime, без требования доступности внешнего relay. Ошибка зависимости не должна запускать бесконечные liveness restarts. Management listener — loopback/private plane с отдельным доступом. Для desktop — локальный component health/diagnostic bundle и UI status, Kubernetes probes ему не требуются.

**Security audit:** pairing/revocation, membership/roles/policy changes, admin operations, key lifecycle, backup export/restore, update verification/promotion, rejected authorization. Record: event_id, timestamp, verified actor/device, action, resource reference, decision/reason, policy version, operation ID. Не журналировать содержимое сообщений. Критическое изменение и audit intent коммитятся совместно через transactional audit outbox; sink idempotent, append-only, доступ отдельной роли, защита от изменения и политика retention. Chain/hash полезен для обнаружения подмены, но не заменяет независимую копию/хранилище с retention lock. Отказ audit sink: bounded durable spool; при исчерпании budget блокировать управленческую операцию, а не бесконечно расти в RAM.

Нулевой внешний telemetry egress по умолчанию сохранить. Разрешить локальные сигналы и администраторский on-prem OTel Collector. Это уточняет Product P4 «Zero-Telemetry», сохраняя privacy и обеспечивая диагностику. Propagation и ограничения данных опираются на [OpenTelemetry context propagation](https://opentelemetry.io/docs/concepts/context-propagation/) и [Baggage](https://opentelemetry.io/docs/concepts/signals/baggage/).

### 2.4. Enterprise Security и контракты

**S1 / P0 — закрыть application plaintext path.** Удалить ветвь `cloud => payload` в `seal_and_send` (`session.rs:1161–1165`) и decode обычного Chat из cloud `ciphertext` (`:265–278`). Ввести `EncryptedApplicationEnvelope` как отдельный тип, который можно получить только от crypto port; отсутствие MLS оставляет pending intent/ошибку `EncryptionNotReady`. Handshake/control messages определить отдельной ограниченной схемой; они не должны открывать generic application payload downgrade.

**S2 / P0 — authentication не равен authorization.** Подпись envelope проверяется (`server/protocol.rs:61`), но membership check отсутствует в push (`:95–109`), write (`:158–166`) и sync (`:174`; `server/db.rs:122`). Создать проверенный principal с привязкой transport endpoint↔envelope signer; policy enforcement до каждого действия. Для корпоративного режима нужны `tenant_id`, `user_id`, `device_id`, membership version и роли owner/admin/member + ABAC device status/resource/operation. Самоподписанный ключ не дает доступа к произвольному chat. При single-tenant deployment все равно обязателен chat ACL. Административный SSO/OIDC связывать с device credential enrollment; endpoint identity сама по себе не является корпоративной учетной записью.

Разделить полномочия process/service identities: public gateway не получает release signing key, updater не получает MLS keys, telemetry exporter не читает plaintext DB. Service OS account — без admin/root; writable paths и egress заданы политикой; mTLS/workload identity для внутренних сетевых API. Проверка на каждом resource access соответствует принципам [NIST SP 800-207](https://csrc.nist.gov/pubs/sp/800/207/final).

**S3 / P1 — автор сообщения должен быть end-to-end аутентифицирован.** `ServerEnvelope` содержит sender без оригинальной подписи (`protocol/types.rs:46`); `MlsEngine::decrypt` возвращает application bytes, теряя authenticated MLS sender (`crypto/mls.rs:274`); `ingest_mls` использует переданный sender (`core/session.rs:1358`). Скомпрометированный sync server может приписать действительный ciphertext другому автору. Возвращать authenticated credential/group/epoch/body, проверять credential binding и соответствие маршруту/отображаемому sender. Сохранять исходную подписанную application оболочку либо эквивалентную end-to-end binding. Это риск authenticity; расшифровка MLS сервером здесь не доказана. [RFC 9420](https://www.rfc-editor.org/info/rfc9420/) не снимает с приложения обязанности связать credential с identity.

**S4 / P1 — KeyPackage ownership и abuse.** `KeyUpload` доверяет `upload.endpoint_id` (`server/protocol.rs:147–149`; `db.rs:57`), query удаляет пакет через pop (`db.rs:76`). Ownership выводить из verified principal, package signature/credential сверять с ожидаемой identity; ограничить inventory/expiry/consumption, получение сделать идемпотентным по request ID. Сценарии — загрязнение/исчерпание чужого inventory. Полный захват E2EE этим путем не доказан: основной bootstrap использует P2P packages.

**S5 / P1 — blob integrity.** Сервер игнорирует hash от `blobs.add_slice`, пишет под заявленным hash и ACK даже при ошибках (`protocol.rs:181–186`; `db.rs:157–160`). Client fallback не сверяет bytes (`sync/client.rs:238`). Проверять BLAKE3 на обеих границах, immutable CAS/put-if-absent, durable ACK, ACL/capability, byte quota и GC. Удалить дублирующий небезопасный raw blob fallback после миграции. Blob hash не является полномочием; encryption attachments и access control должны иметь явный контракт.

**S6 / P1 — key custody.** `mls_signer.bin` содержит сериализованный signer (`mls.rs:383–407`), provider secrets сохраняются в `mls.redb` (`:346`). Unix permissions выставляются после write с игнорированием ошибки, явного Windows ACL в этом коде нет. Читающий профиль/backup может получить ключи; утверждать world-readable без проверки ACL нельзя. `KeyStore` с OS protection (DPAPI/Keychain/Secret Service), защищенный master key для envelope encryption локальных данных, restrictive permissions при создании, rotation/revocation, управляемый encrypted backup. На сервере — secret mounts/secret manager, scoped workload credentials; public verification root допустимо встраивать, это не секрет.

**S7 / P1 — durable idempotency.** Volatile replay filter (`server/protocol.rs:45`) дополняет подпись, но после restart/eviction не заменяет уникальный `(principal, operation_id)` в storage. `save_envelope` каждый раз выдает новый seq (`db.rs:97–119`); server ACK сейчас содержит chat/seq, а не устойчивый message operation identity. Добавить уникальный ID в signed contract и вернуть сохраненный результат при повторе. Обещать at-least-once transport + идемпотентные эффекты, а не недоказуемый end-to-end exactly-once.

**Schema validation:** Cap'n Proto, фиксированные IDs, protocol version и frame limit уже существуют. Дополнить semantic validation: allowed variant по ALPN/phase; длины text/name/list/KeyPackage/attachments; counters и checked arithmetic; budget decode/traversal/allocation; total reply bytes; negotiated capabilities/версия; sender/group/chat consistency; валидные DTO результатов. Domain constructors исключают невалидные состояния. Валидация на входе и выходе каждого adapter; неизвестный enum/version — явная compatibility error, не silently default. Не заменять Cap'n Proto на JSON ради слова DTO.

**Исправить обещания Product P4:** «100 сообщений/24 часа гарантируют PCS» заменить политикой self-update с успешным распространением commit, проверкой эпох и revocation; срок сам по себе не дает гарантии. Multi-pass overwrite redb не считать доказательством удаления всех копий SSD/snapshot/backup; определить DEK lifecycle, cryptographic erase и границы retention. Memory zeroize уменьшает время жизни secrets, но не доказывает отсутствие всех копий plaintext в UI/OS. Процедуру sanitization валидировать по [NIST SP 800-88 Rev. 2](https://csrc.nist.gov/pubs/sp/800/88/r2/final).

### 2.5. Тестируемость и инженерное качество

**Реальные основы:** store persistence/index/pagination/two-phase outbox/reactive tests; crypto MLS roundtrip/restart/tamper/replay; core receipt/timeout/session flows; loopback QUIC+redb в `glyph-sync/src/client.rs:406` и `glyph-server/src/protocol.rs:239`. Их сохранить. Fmt/Clippy `-D warnings`/nextest/doctests присутствуют (`.github/workflows/ci.yml:25–37`). Нельзя описывать проект как «без тестов/транзакций».

**Разрыв:** `test_incoming_message_deduplication` (`session.rs:2748`) проверяет insert/find/count, не повтор handler/ACK. Updater test (`updater.rs:1164–1230`) вручную копирует файлы вместо вызова production installer. Обычный test обращается к живому GitHub (`:1078`), делая общий CI зависимым от сети/rate limit. Обещанные continuous fuzz/chaos в старом roadmap не подкреплены обнаруженными targets/workflow.

Пирамида и обязательные сценарии:

1. **Unit/property:** pure domain FSM, authorization matrix, semantic DTO validation, retry budget, fake clock/RNG, old-attempt timeout, terminal status monotonicity. Моки/фейки через узкие domain ports; не мокать каждую функцию.
2. **Integration с реальными adapters:** временный redb с close/reopen, loopback QUIC, identity/MLS persistence, bounded channel saturation, disconnect и повтор ACK. Fault injection на commit/fsync/rename/transport после enqueue, disk full, corruption, SIGTERM. Redb не нуждается в Testcontainers. Для выбранного server PostgreSQL/object storage/collector использовать Testcontainers или эквивалентные ephemeral окружения CI с реальной зависимостью.
3. **Contract:** golden Cap'n Proto vectors, N/N−1 compatibility и unknown fields/variants; principal↔DTO binding; original sender integrity через untrusted server; ACK означает durable state; provider adapters удовлетворяют общему contract suite.
4. **End-to-end/recovery:** отдельные клиентские процессы; crash в каждой точке inbox/outbox/MLS/installer; reconnect/gaps; потерянный receipt; partial DLL install/boot failure/rollback; migration retry. Проверять production path, не скопированный алгоритм.
5. **Platform/UI:** GPUI entities и реальные interactions feature boundaries; Windows/Linux/macOS smoke для поддерживаемых платформ. Hardware media tests отдельно от deterministic unit suite. Live network smoke — отдельный явный job.

Security gates: Rustfmt, Clippy и type-check supported feature/platform matrix; SCA advisories+license policy (`cargo audit`/`cargo deny` или эквивалент), включая native/FFmpeg/SDK; SAST с анализом небезопасных блоков и FFI; secret scanning; fuzz codecs/tickets/DTO/archive/migration readers; sanitizer/Miri только для совместимых targets. Проверять Git dependencies и native binaries в SBOM. Coverage — диагностический сигнал, а критерий выпуска — прохождение перечисленных инвариантов/negative tests.

### 2.6. Конфигурация, CI/CD, deployment и данные

**C1 / P0 — supply chain и promotion.** Checksum обязателен и проверяется (`updater.rs:827–850`), но берется из того же release (`:424–445`). Это не аутентификация издателя. Подписанный manifest: channel/version/platform/hash/size/expiry/min-compatible-schema; independent trusted root, rotation/revocation, anti-rollback/freeze. Принципы — [TUF specification](https://theupdateframework.github.io/specification/latest/). Подписи обязательны уже для full archives, не только будущих delta.

Release `publish-release` зависит от build jobs, а не CI (`release.yml:267`); `LATEST` меняется до сборок (`:105–123`). Existing release может стать draft, assets clobber, failed cleanup может его удалить. Требуется pipeline: exact source SHA → quality/security gates → immutable signed candidate → platform/upgrade smoke → promotion → pointer update **последним**. Serialize promotion, retries по digest; опубликованный release не перезаписывать/не удалять при failed rerun. Branch protections и environment approvals вне репозитория не проверялись.

**C2 / P0 — установка.** `self_replace` executable (`updater.rs:752`) и отдельные DLL copy (`:773`) не являются атомарной заменой bundle; manifest write error игнорируется (`:797`). Cleanup удаляет `.old_update` до boot-success (`main.rs:104`; updater.rs:690). Вернуть целевую one-shot installer модель из `UPDATER_ARCHITECTURE.md`: versioned staging directory → verify → quiesce parent → journal → switch active version → restart → durable boot acknowledgement → GC. Автоматический rollback/roll-forward с schema compatibility; не откатывать бинарник на несовместимую БД. Installation по directory/manifest allowlist; запрет выхода за root, нежелательных links и resource bombs.

**C3 / P1 — ресурсы updater.** Весь архив копится в RAM (`updater.rs:397–402`), ZIP/TAR не имеют общего unpack budget (`:570,602–634`). Существующие enclosed/path checks сохранить. Ввести streaming download/hash в файл, hard size limit, max entries/unpacked bytes/ratio, free space check и deadline metadata. Не считать trimming working set доказательством ограниченной памяти.

**C4 / P1 — воспроизводимость и POLP pipeline.** `Cargo.lock` есть, но build без `--locked`; Rust stable/action tags/latest плавают. Windows FFmpeg/Cap'n Proto получают внешние бинарники без независимой digest verification; `choco --allow-empty-checksums` (`release.yml:221`) ослабляет проверку. Pin toolchain/action SHA/native digest, проверять происхождение, SBOM+provenance. `contents: write` (`release.yml:19–20`) сузить до publish job; краткоживущий scoped credential вместо общего долгоживущего токена, где платформа позволяет. Не называть публичный relay URL или release verification key секретом; hardcoded private secrets этим аудитом не обнаружены.

**C5 / P1 — конфигурация.** Preferences типизированы serde, но parse/read ошибки превращаются в default (`prefs.rs:213–216`), write неатомарен (`:253`). Core повторно разбирает тот же JSON вручную (`session.rs:47–82`); main меняет process env через `unsafe set_var` после старта Tokio (`main.rs:151–172`). Ввести `load → parse → validate → managed policy merge → immutable RuntimeConfig`, передавать явно до запуска workers. Различать NotFound, CorruptConfig и UnsupportedVersion; поврежденную security policy не заменять defaults. Schema/range/URL/allowlist validation, versioned config, redaction, atomic tmp+sync+rename+recovery save. Настройки пользователя отделить от admin policy и secrets. `.env` может быть dev input после validation, не production secret store.

12-Factor применять к **server**: config/secret refs извне, reproducible build/release/run, внешние stateful backing services, disposable workers, logs как поток, отдельная admin plane и явные concurrency limits. Local-first desktop намеренно сохраняет локальное состояние; требовать его stateless ради чеклиста ошибочно. Режим offline и recovery составляют его контракт.

**C6 / P1 — migrations с риском потери ключей.** Инициализация redb транзакционна, auto-index имеется (`glyph-store/src/store.rs:53–77`), но versioned schema/journal/compatibility window нет. Особенно опасна legacy MLS migration (`glyph-crypto/src/mls.rs:65–99`): ошибки insert/commit игнорируются, исходный файл удаляется даже после failed read/parse/commit. Исправить как release blocker для установок с legacy data: source сохранять до успешного durable commit+reopen validation; unknown/corrupt source — fail closed/quarantine. Все migrations имеют ID/checksum/preconditions/postconditions, checkpoint, idempotent rerun, exclusive lock, backup и restore evidence. Для shared server schema — expand/contract и N/N−1 rolling compatibility. Не смешивать irreversible migration и автоматический бинарный rollback.

**C7 / P1 — server HA и независимое масштабирование.** `ServerDb` — один redb и локальные blobs, один процесс. ACID одной машины не дает failover/replication. Desktop redb оставить. Для целевого HA server выбрать PostgreSQL с транзакционными seq/idempotency/membership/outbox, HA failover и подтвержденным durability; encrypted blobs в object storage с retention/backup. QUIC gateway — stateless кроме соединений, routing/subscription sharding по chat; durable delivery state вне него. Redis/pub-sub, если понадобится, только сигнал об изменении, не источник сообщения. На первом этапе допустим DB outbox dispatcher; Kafka/NATS вводить лишь после измеренной потребности, сохраняя per-chat ordering и duplicate handling. Deployment включает IaC/manifests, non-root/read-only rootfs, secret refs, probes, resource limits, graceful termination, disruption budget и разные failure domains. Сам факт Kubernetes или двух pods не устраняет единственную БД.

## 3. AS-IS → TO-BE: контракты и инварианты

Ниже **псевдокод**, не готовые сигнатуры GPUI/OpenMLS/redb. Реализация должна проверить API и доказать транзакционные свойства.

### 3.1. Безопасный прием application envelope

```rust
// AS-IS: verify signature, but trust arbitrary chat_id; no signer/transport binding.
// Server overwrites incoming.sender with env.sender; original proof is lost on forwarding.
// TO-BE: apply budgets first; authenticate, validate semantics, then authorize.
async fn accept_application(connection, raw, context) -> Result<DurableAck> {
    let bounded = limits.check_frame_and_decode_with_budgets(raw)?;
    let principal = authenticator.verify_transport_and_envelope(connection, &bounded)?;
    let dto = contracts.validate_semantics(bounded)?;
    authorization.require(&principal, Action::Write, dto.chat(), policy_version)?;
    let encrypted = EncryptedApplicationEnvelope::try_from(dto)?; // no Chat plaintext
    delivery.accept_idempotently(principal, encrypted, context).await
}

struct AuthenticatedApplication {
    message_id: MessageId,
    chat_id: ChatId,
    author: VerifiedDeviceCredential, // derived from authenticated MLS sender
    epoch: Epoch,
    body: ValidatedMessageBody,
}
```

### 3.2. Crash-safe inbox/outbox и MLS state

```rust
// AS-IS: update_cursor(seq); emit_to_core(env); decrypt(); insert(); ignore error.
// TO-BE: receive durably, then apply ordered with recovery.
inbox.persist_unique(chat, seq, operation_id, encrypted_bytes)?;

message_uow.transaction(|tx| {
    let next = tx.next_contiguous_inbox(chat)?;
    if let Some(ack) = tx.previous_result(next.operation_id())? { return Ok(ack); }
    let authenticated = crypto.apply_in_transaction(tx, next)?;
    tx.verify_author_and_group(&authenticated)?;
    tx.insert_message_and_indexes(&authenticated)?;
    tx.save_mls_transition()?;
    tx.mark_inbox_applied(next.id())?;
    tx.advance_contiguous_applied_cursor(chat, next.seq())?;
    tx.enqueue_receipt(next.operation_id())?;
    tx.save_operation_result(next.operation_id())
})?; // only now publish invalidation / dispatch receipt

// Sending: transaction persists MLS transition + ciphertext + Pending + outbox.
// Worker retries the persisted ciphertext with the same operation_id.
// ACK clears outbox only after the required receiver/server durable guarantee.
```

**Критическое условие:** текущие `glyph.redb` и `mls.redb` — разные базы. Нельзя объявить их общей транзакцией оберткой `transaction()`. Нужен transaction-aware MLS storage adapter в том же хранилище либо durable operation journal с recovery/replay protocol. Выбор закрепить ADR и crash-тестами, включая epoch transitions. Received envelope может быть сохранен отдельно, но applied cursor/MLS/domain result должны иметь согласованное восстановление. Server ACK и recipient Delivered — разные гарантии.

### 3.3. Контракты вместо доступа UI к БД

```rust
trait MessagingCommands {
    async fn send(&self, command: ValidatedSend, context: OperationContext)
        -> Result<CommandAccepted, CommandError>;
}
trait MessageQueries {
    async fn page(&self, chat: ChatId, cursor: Option<PageCursor>, limit: PageLimit)
        -> Result<Versioned<MessagePage>, QueryError>;
    fn watch(&self, chat: ChatId) -> QuerySubscription; // Lagged => resnapshot
}

// UI keeps drafts/selection/scroll and a bounded query projection.
// CommandAccepted means durable intent, not Delivered.
// Overloaded => keep draft and show a typed error; no ignored try_send.
```

### 3.4. Lifecycle и независимый completion

```rust
async fn network_request(request) {
    let result = worker.execute_with_deadline(request).await;
    request.reply.send(result.clone()); // completion never waits for UI/diagnostics
    diagnostics.publish_with_explicit_overload_policy(result);
}

async fn shutdown(deadline) -> ShutdownReport {
    readiness.set_draining();
    commands.close_admission();
    durable_work.persist_pending().await?;
    calls.stop_and_join(deadline).await?;
    workers.cancel_and_join(deadline).await?;
    transports.close(deadline).await?;
    telemetry.flush_bounded(deadline).await?;
    report_remaining_recoverable_work()
}
```

### 3.5. Обновление как recoverable state machine

```text
AS-IS: download archive + checksum → replace exe → replace DLLs → save manifest

TO-BE:
Candidate(source_sha, version, platform, schema_range, signed_manifest)
  → Verified → Staged(version_directory, digest)
  → ParentQuiesced → JournalPrepared → ActiveVersionSwitched
  → BootStarted → BootAcknowledged → Committed → GC(previous_version)
                     ↘ timeout/crash: recover journal → rollback/roll-forward
```

Root verification и compatibility проверяются до изменения active version. Повтор installer после kill не повторяет разрушительные шаги вслепую. Release promotion и installation — разные FSM с отдельной идемпотентностью.

## 4. Приоритетный роадмап и измеримая приемка

Полные tickets E1/E2/E3, владельцы, зависимости и связь с Product P1–P5 добавлены в [ROADMAP.md](ROADMAP.md#enterprise-transformation-e1e3--2026-10-23). Порядок обязателен; длительность следует оценить после ADR и baseline, фиксированных сроков без команды/нагрузки этот аудит не обещает.

| Фаза | Результат | Gate |
|---|---|---|
| **Phase 1 / E1 — Quick Wins / Critical** | Закрыты plaintext/access paths, ранние ACK/cursors и channel cycle; legacy migration безопасна; release publication и installer fail closed; базовая диагностика и shutdown | Негативные security и crash/error regression tests проходят; blocked install/promotion не меняют рабочую версию; no false Delivered; доказан отказ cross-chat read/write/subscribe |
| **Phase 2 / E2 — Core Refactoring** | Domain ports, capability features, coherent MLS/inbox/outbox UoW, delivery supervisor, versioned config/schema, production installer journal и scoped authorization | Два процесса восстанавливают delivery после kill в каждой durable точке; lag resync; deterministic integration/contracts; restart/rollback работает на совместимой schema |
| **Phase 3 / E3 — Enterprise Hardening** | HA server/storage, OTel/audit, policy/SSO/device lifecycle, reproducible supply chain, DR/load/chaos/platform evidence | Измеренные SLO/RTO/RPO и capacity; failover/restore drills; release key rotation; reviewed security evidence; открытых P0/P1 без явного принятия риска владельцем нет |

**Инварианты приемки:** (1) application plaintext никогда не попадает в cloud; (2) любой resource access проверяет principal и policy; (3) Delivered означает durable recipient commit; (4) повтор операции не создает повторный эффект; (5) applied cursor не перескакивает непримененный seq; (6) ciphertext/MLS state восстанавливаются согласованно; (7) объем принятой работы ограничен до allocation/spawn; (8) shutdown и install recovery ограничены временем и сохраняют durable intent; (9) telemetry не раскрывает сообщения/ключи.

**Предлагаемые SLO, подлежащие согласованию и измерению:** server availability 99,95% за 30 дней для валидных авторизованных sync requests; server durable accept p99 ≤250 ms при объявленном workload, без клиентского offline/WAN; recipient catch-up measured отдельно. RPO=0 для уже подтвержденных server записей при отказе одного узла только после внедрения соответствующего replicated commit; failover RTO ≤5 минут; восстановление backup RTO ≤60 минут и отдельно измеренный disaster RPO. Нельзя заявлять RPO=0 на потерю всего региона без архитектуры синхронной межрегиональной durability. Доступность устройства получателя не включать в server SLO. Любое исключение/error-budget policy фиксируется заранее.

Capacity acceptance сначала фиксирует профиль: число активных connections/streams, сообщений и bytes/sec, размер history, долю offline, attachment sizes, fanout/group sizes и hardware. Затем проверяет p95/p99, queue age, memory ceiling, disk growth, writer contention и recovery backlog при N и 2N нагрузке. Старые 120 FPS/<75 MB/500 users<45 ms остаются performance hypotheses до воспроизводимого benchmark.

## 5. Что проверено исполнением

Команда: `cargo test -p glyph-protocol -p glyph-store -p glyph-crypto --locked --offline`.

Результат: **31/31 unit/integration-style tests passed**: crypto 10, protocol 10, store 11; doctests этих crates — 0. Сначала два MLS теста получили `PermissionDenied` в стандартном temp; повтор с `TEMP`/`TMP = D:\glyph\target\enterprise-audit-tmp` прошел полностью. Это ограничение среды, не выявленный дефект MLS. Исходники/тесты для обхода не менялись.

Полный workspace CI, UI/platform/hardware tests, нагрузка и описанные exploit/crash scenarios не запускались. Зеленые 31 тест не подтверждают отсутствие перечисленных дефектов: необходимые негативные и recovery scenarios пока не покрыты этим прогоном. Аудит изменяет документацию и приоритеты; runtime исправления перечислены как будущие задачи, а не как уже выполненные.

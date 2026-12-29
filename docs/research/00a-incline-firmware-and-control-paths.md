# 00a — Incline у W2 Pro: прошивка, BLE module, обходные пути управления

**Date:** 2026-12-28. **Status:** research, только чтение (web + локальные docs; дорожка и BLE не трогались, ничего не скачивалось).
**Context:** [003](../tasks/003-yesoul-w2-pro-controller.md) (incline verdict), [001](001-yesoul-ble-protocol.md), [005](005-rf-sniff-devices-incline-remote.md), [007](007-yesoul-led-strip-protocol-apk.md), [gatt-snapshot](gatt-snapshot.json).

Confidence: **confirmed** — первичный источник или наше железо; **likely** — косвенные, но согласованные данные; **unknown** — не установлено.

## Вердикт

- Обновления прошивки, добавляющего incline по BLE, **не найдено** (нет ни публичной прошивки, ни changelog, ни OTA в UI). Сторонний владелец W2 Pro (октябрь 2026) получил тот же `80 03 04` и подтвердил: в YESOUL app управления наклоном нет.
- Перепрошивка BLE module **не рекомендуется**: образа нет, чип определён лишь косвенно, и не доказано, что от module вообще есть путь к мотору наклона.
- **Рекомендация:** путь (c) — ESP32 + CC1101 повторяет RF-команды пульта. Пульт, вероятно, 433.92 MHz. Первый шаг дешёвый и обратимый: захватить кадры пульта. Дорожка не вскрывается.

## Q1. Официальная прошивка и соседние модели

| Утверждение | Confidence | Источник |
|---|---|---|
| Release notes / инструкции по firmware upgrade для Yesoul treadmills не найдены; App Store notes — в основном «bug fixes» | unknown (отсутствие находки ≠ отсутствие) | [App Store][appstore] |
| W2 Pro: наклон 0–10 % меняется пультом; manual велит при регулировке стоять обеими ногами на боковых платформах | likely (manual, читался через поисковые выдержки) | [manual p.13][m13], [manuals.plus][mplus] |
| Второй W2 Pro: `0x03` всегда `80 03 04` (стоя и на 0.5 km/h), в т.ч. после unlock-кадра YPOO в `d18d2c10`; `0x2ACD` flags `0x2486` без inclination; в app наклона нет | confirmed (независимый отчёт) | [qz#5343][qz5343] |
| «Исправление» в qdomyos-zwift (`YS_W2` → `yesoul_treadmill`) **не управляет мотором**: QZ подставляет запрошенное значение как виртуальный наклон (для elevation/kcal), пользователь сам повторяет пульт | confirmed (код + PR) | [qz#5344][qz5344], `horizontreadmill.cpp` |
| Yesoul app 2.10.71 ведёт все свои treadmills по FTMS | likely (чтение APK третьим лицом) | [qz#6203][qz6203] |
| W2 Lite: наклон тоже только пультом | likely | [W2 Lite manual][w2lite] |
| Есть Yesoul-модель с наклоном из app / по BLE | unknown — не найдено | — |

Версии нашего экземпляра (DIS): `0x2A26` Firmware = `V357`, `0x2A27` **Hardware** = `SDC_W2_BT_V3.03-50-54`, `0x2A28` Software = `V0.0.1_20251120`. Раньше в 001/006 строка `SDC_W2_BT_…` ошибочно называлась FW; исправлено.

## Q2. BLE module / SoC

**Платформенные совпадения** (одинаковые `d18d2c10`, `FAB0`–`FAB3`, `FFF0`, System ID с префиксом `2B:80`):

| Устройство | DIS | Источник |
|---|---|---|
| Sperax/Lysole L400 (walking pad) | FW `V356`, HW `V1.0.8_240822` | [L400 repo][l400] |
| Yesoul bike `ys-002` | FW `V128`, HW `M1_V1.2_201211_W8100_M2` | [KICKR CLIMB repo, BLE log][redback] |
| наш W2 Pro | FW `V357` | gatt-snapshot |

- **Гипотеза (likely, косвенно):** это один firmware-стек BLE module, а `W8100_M2` = модуль **WiseSun WS8100-M2** на SoC **WS8100** (BLE 5.0, 32-bit RISC, 512 KB/1 MB flash). Тогда `WSOTA` = «WiseSun OTA». Маркировка чипа именно в W2 Pro **не видна**; связи `WSOTA`/`0xFAB0` с WiseSun в источниках **нет**. [datasheet][ws-ds], [WS8100-M2][ws-m2]
- Sperax RM-01 использует другой модуль (WiLink `WLT6200`, vendor protocol на `FFF0`) — не переносить его выводы на нас. [sperax-rm01][rm01]
- FCC: у Yesoul (`2A3YB`) есть filing модели **`YS-TW2`** (= W2/W2 Pro по manual), дата 2025-08-27; его internal photos могли бы показать чип. Открыть не удалось (403). [device.report][devrep]
- **Readout/patching:** debug — cJTAG/JTAG, toolchain Keil + J-Link (datasheet, по выдержкам). Read protection, secure boot, подпись OTA-образа, доступный SDK — **unknown**. AES-128 в чипе ничего из этого не доказывает.
- `supportOTA = 0` в feature bitmap `0xFF01` (007): app не предлагает OTA этому устройству. Наличие `FAB0` не значит, что OTA-путь рабочий.
- Практичность: **низкая**. Нужны вскрытие, J-Link, незалоченный dump и реверс RISC-прошивки без SDK.

## Q3. Есть ли у BLE module провод к мотору наклона

- W2 Pro, manual: `E01` — потеря связи между **lower controller** и **electronic board**, т.е. плат минимум две. **likely** [mplus]
- Где на них стоят BLE module и RF-приёмник, какой протокол между платами, уровни, baud rate — **unknown**; teardown Yesoul не найден.
- Наше железо: module передаёт скорость в обе стороны, значит канал к логике ленты есть. Но `0x2ACC` не заявляет Inclination Target, `0x2AD5` нет, в `0x2ACD` нет incline, пульт не даёт BLE-трафика (003). Прошивка module, вероятно, вообще не знает о наклоне. Умеет ли console↔module протокол передать команду наклона — **unknown**: патча module может быть мало, придётся менять и console MCU.
- Аналогии (другие машины, не доказательство для нас): console↔motor board часто UART с кадрами и checksum ([Domyos, 2400 baud][domyos]); встречается и не-UART (PDM — [Everlast MITM][leaper]; pulse-width — [silios][silios]); есть замена console на ESP32 с командами speed/incline ([ESPHome-Treadmill-FTMS][esph]); уровни нередко 12 V.

## Q4. Сравнение путей

| Путь | Feasibility | Цена | Brick risk | Safety risk | Что узнать сначала | Первый дешёвый шаг |
|---|---|---|---|---|---|---|
| (a) официальное обновление | очень низкая | 0 | мин. | мин. | есть ли вообще | письмо в Yesoul support |
| (b) patch/reflash BLE module | низкая | J-Link + недели реверса | **высокий**, образа для восстановления нет | высокий: своя прошивка управляет лентой | чип, read protection, есть ли путь к наклону | FCC photos `YS-TW2` |
| (c) ESP32 + CC1101, RF replay | **высокая**, если fixed code | ESP32+CC1101 дёшево; RTL-SDR ~1–1.6M IDR (005), опционален | нет | средний: наклон без человека, open-loop | частота, modulation, fixed vs rolling code | захват ↑/↓ пульта |
| (d) optocouplers на кнопки пульта | **высокая**, от кода не зависит | ESP32 + optocouplers; нужен донорский пульт | пульт (пайка) | средний, тот же | разводка кнопок (matrix/GPIO) | вскрыть пульт, сфотографировать плату |
| (e) UART MITM console↔controller | средняя, неизвестна | logic analyzer, level shifter | средний (плата) | **высокий**: mains внутри, ошибка = движение ленты | протокол, уровни, где команда наклона | пассивный capture обесточенно подключённым анализатором |

**Пульт.** Filing `2A3YB-YS-YKQW2` — пульт Yesoul, 433.92 MHz, 2025-08-26, есть internal photos и test report ([fccid.io][fcc-rc]). Что это пульт именно W2 Pro — **likely** (код `YKQ`+`W2`, даты рядом с `YS-TW2`), сами exhibits не открывались. Отдельная продажа запасного пульта **не найдена** — спросить support. Пульт привязывается: включить дорожку, после beep в 10 с нажать Start/Stop ([manual p.9][m9]). Вытесняет ли второй пульт первый — **unknown**. Аналогия L400: дешёвый OOK-передатчик, свой 40-bit кадр ([L400 repo][l400]).

**Safety для (c)/(d).** Manual требует стоять на боковых платформах при изменении наклона — автоматика не должна менять его неожиданно для идущего. Обратной связи по наклону нет: состояние — только счётчик команд; нужен homing («вниз» N раз до 0) и учёт ручных нажатий пультом (их не видно, если не слушать 433 MHz тем же CC1101). Команду Start/Stop не реплеить без необходимости; power switch всегда под рукой.

## Recommended next steps

1. Оператор, 0 денег: спросить Yesoul support (firmware для incline; запасной пульт); открыть в браузере FCC `YS-YKQW2` (internal photos, частота) и `YS-TW2` (module).
2. Захватить пульт: CC1101 на ESP32 в RX (он же потом TX), либо RTL-SDR V4 + URH. Снять по 5+ нажатий ↑ и ↓; одинаковые кадры → fixed code.
3. Fixed code → replay, затем command в daemon (`incline up/down`) через serial/Wi-Fi к ESP32, с лимитом и homing. Rolling code или неразборчиво → путь (d).
4. (b) и (e) не открывать без отдельного решения оператора: запрет на firmware/OTA в силе, в `FAB0`/`FF00` не писать.

## Что искали и не нашли

- Firmware/OTA-обновление W2 Pro, W2, W1, sibling-моделей (EN и 中文: `野小兽 走步机 固件 升级 坡度 遥控器`); Reddit-тредов не нашлось.
- Teardown/фото плат Yesoul; FCC/SRRC internal photos самой дорожки или её module; SRRC-записи.
- Документацию `WSOTA` / сервиса `0xFAB0` (web + GitHub code search); SDK, read protection, подпись OTA для WS8100.
- Продажу отдельного пульта W2 Pro.
- `fccid.io`, `fcc.report`, `device.report`, `manuals.plus`, `manualslib`, Yesoul support отвечают fetcher-у `403`: всё по ним взято из поисковых выдержек. Локального decompile APK в репо нет — 007 не перепроверялся.

## Sources

[appstore]: https://apps.apple.com/us/app/yesoul-fitness/id1517375015
[m9]: https://www.manualslib.com/manual/4074209/Yesoul-W2-Pro.html?page=9
[m13]: https://www.manualslib.com/manual/4074209/Yesoul-W2-Pro.html?page=13
[mplus]: https://manuals.plus/yesoul/w2-pro-walking-pad-manual
[w2lite]: https://manuals.plus/asin/B0G58M1BC7
[qz5343]: https://github.com/cagnulein/qdomyos-zwift/issues/5343
[qz5344]: https://github.com/cagnulein/qdomyos-zwift/pull/5344
[qz6203]: https://github.com/cagnulein/qdomyos-zwift/pull/6203
[l400]: https://github.com/Duresa7/Sperax-L400-Treadmill-Remote
[redback]: https://github.com/redbackoperations/iot/blob/main/Drivers/kickr_climb_and_smart_trainer/sample_data/ftms_service_and_characteristic_read_sample_1.log
[rm01]: https://github.com/nathanabrewer/sperax-rm01
[ws-ds]: https://datasheet.lcsc.com/lcsc/2106070205_wisesun-WS8100_C2686219.pdf
[ws-m2]: https://www.lcsc.com/product-detail/C19185754.html
[devrep]: https://device.report/fujian-yesoul-health-technology
[fcc-rc]: https://fccid.io/2A3YB-YS-YKQW2/Label/LABEL-LOCATION-8609322
[domyos]: https://dev.to/endes/analyzing-the-communication-protocol-of-the-decathlon-walk-by-domyos-3a36
[leaper]: https://github.com/Leaper-K/Smart-treadmill-
[silios]: https://www.silios.gr/2026/12/i-taught-my-dumb-walking-pad-to-count-steps-and-calibrated-it-with-a-croc/
[esph]: https://github.com/samsonovss/ESPHome-Treadmill-FTMS

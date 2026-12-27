# Реквизит накопления с прямым EnumRef

Байтовые эталоны Designer XML 2.20, платформа 8.3.27.2342. Источник
Turnovers/Managed — ручная серия `accumulation-enum-attribute-native`;
Turnovers/Automatic и Balance/Managed — серия
`accumulation-enum-attribute-native-retry` от 27 декабря 2026 года.
Файлы `*.v1.xml` взяты из `fixture/v1/src/AccumulationRegisters`,
`*.v2.xml` — из обратной выгрузки `after/AccumulationRegisters` соответствующей
серии. Здесь сохранены исходные BOM, CRLF и UUID.

| Профиль | Прежние реквизиты | Смещение вставки с BOM | Новый UUID в эталоне |
| --- | --- | ---: | --- |
| Turnovers / Managed | PriorState | 5153 | `6fc53958-2fda-406d-8a5e-60598d69e346` |
| Turnovers / Automatic | Нет | 4168 | `d4538c5f-2f57-4d4a-813c-b7d7454ae57e` |
| Balance / Managed | PriorState | 5137 | `331f9297-638f-4fac-b0ee-ed6643314b6d` |

Вставка `Attribute.ProbeState` содержит 987 байт и 31 CRLF. Между v1 и v2
меняется только эта вставка. У Balance/Automatic успешной ручной приёмки нет.

`mod.rs` собирает точные исходные проекты для CLI, RPC и Tools. Совпадающие
дескрипторы, `eska.toml` и Turnovers/Automatic v1 переиспользуются из соседнего
`accumulation-dimension`. Общий модуль управляемого приложения всех трёх новых
проектов отличается от прежнего префиксом запуска `ATT-` вместо `DIM-`.
Модули `*.Probe.bsl` сохранены без изменения. Они служат частью побайтовой
проверки исходников. Продуктовые тесты их не исполняют.

Проверки сравнивают первый план с обратной выгрузкой, подставляя только UUID
нового поля, и затем применяют именно этот план. Снимки зависимостей включают
корень, оба регистратора, перечисление и `Catalog.F_Buckets` существующего
измерения. `ConfigDumpInfo.xml` не создаётся продуктовой операцией.

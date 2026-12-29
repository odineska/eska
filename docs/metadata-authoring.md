# Создание конфигураций, объектов и форм через CLI

Человек, ИИ и Explorer используют одно Rust-ядро. CLI принимает семантические
запросы: вид объекта, владельца, свойства и операции формы. Пути файлов,
служебный XML, UUID и внутренние идентификаторы определяет backend.
Для изменения исходников установка платформы 1С не требуется.

Поддерживается Designer XML. Доступные операции и виды нужно получать через
`object-schema` для выбранного проекта и родителя. Explorer использует те же
снимки и операции для интерактивного редактирования. Границы поддержки по
семействам объектов описаны в [матрице покрытия](metadata-coverage.md).

## Начать с пустого проекта

Для нового самостоятельного проекта:

```bash
eska new demo-metadata --type configuration --workflow trunk --platform-version '' --no-vcs
cd demo-metadata
eska metadata object-schema --format json
eska metadata create --kind configuration --name Demo --no-input --format json
```

`new` создаёт каркас проекта. Следующая команда создаёт начальную управляемую
конфигурацию с русским языком и собственными UUID, включая семь внутренних
объектов платформы. Каталог исходников должен быть пустым; допускается пустой
`.gitkeep`. Повторное создание не перезаписывает существующую конфигурацию.
Свойства конфигурации затем меняются через `metadata inspect/check/apply`.

Для существующей выгрузки используйте обычное подключение проекта, а для CF —
[`eska new --from`](user-guide.md). Не копируйте служебные UUID из другой конфигурации.

## Найти объекты и допустимые операции

```bash
eska metadata object-schema --format json
eska metadata object-schema --kind event-subscription --format json
eska metadata list --kind document --limit 50 --format json
eska metadata list --kind document --search Заём --format json
eska metadata object-schema --parent 'document:ВыдачаЗайма' --format json
eska metadata list --parent 'document:ВыдачаЗайма' --kind form --format json
eska metadata inspect --object 'document:ВыдачаЗайма'
```

`list` возвращает непосредственные объекты выбранного владельца, раскрывая
служебные группы дерева. Он не обходит рекурсивно все файлы конфигурации.
`nextAfter` передаётся следующему вызову как `--after`; лимит страницы — 1–500.
Для выбора другого проекта workspace используется `--project NAME`.
Неоднозначный выбор проекта завершается ошибкой.

`object-schema` содержит:

- `operations`, `allowedKinds` (те же значения, что в `kinds`) и `kindOptions` описывают операции и виды для текущего проекта и родителя;
- `requiredProperties`, `referenceProperties`, `typeProperties` и `propertyCaptions`:
  обязательные поля, свойства со списками ссылок и типов, подписи из общих словарей платформы;
- `uniqueProperties`: свойства, которые копия должна изменить при совпадении
  с существующим объектом, например `RootURL` HTTP-сервиса;
- `moduleRoles` и `moduleOptions`: отсутствующие допустимые роли модулей и их локализованные названия;
- `requestSchemas` содержит JSON Schema запросов `create`, `create-module`, `copy`,
  `delete`, `form-edit` и, для доступного [мастера формы документа](#мастер-формы-документа),
  `create-document-form`;
- `preparedPlans`: возможность проверить и затем применить точный сохранённый план.

В CLI ключ вида имеет форму `common-module`, `document`, `catalog`.
В JSON `request.kind` используется стабильное значение модели, например
`CommonModule`, `Document`, `Catalog`: оба значения явно указаны в `kindOptions`.
Имена объектов, идентификаторы, ключи и значения JSON не переводятся.
Подписи возвращаются сразу для `ru-RU` и `en-US`.

Создание, копирование и переименование используют общую проверку имён.
Имена стандартных полей, например `Ref`/`Ссылка` и `Period`/`Период`,
зарезервированы у соответствующего владельца даже при отключении поля.
Реквизиты, табличные части, измерения, ресурсы, реквизиты адресации и признаки
учёта одного владельца используют общее пространство имён. Признаки учёта
субконто, команды и формы имеют отдельные пространства имён.

После выбора вида запросите `object-schema --kind KIND`. В `initialFields`
появятся допустимые варианты обязательных полей и полей с уникальностью:
типы источников подписки, ссылки на существующие документы, задачи и реквизиты,
группы команд и HTTP-методы.
`kind` поля определяет форму значения, `multiple` — возможность выбрать
несколько вариантов, `options` содержит машинные ключи и обе подписи.
Варианты вычисляются только для выбранного вида, общий запрос схемы не
перечитывает все объекты ради всех возможных списков. Если способ создания
меняет набор обязательных полей, `creationVariant` описывает выбор и его
привязку. Для обычной таблицы `requiredProperties` остаётся совместимой
со старыми клиентами.

## Мастер формы документа

Получите ID документа из `metadata list --kind document`. Передайте его как
родителя и укажите вид `form`. Обе команды только читают исходники и возвращают
одинаковый `result`.

```sh
eska metadata object-schema --parent 'document:Заявка' --kind form --format json
printf '%s\n' '{"parent":"document:Заявка","kind":"form"}' |
  eska tools call metadata.object_schema > schema.json
```

Для пустой формы по-прежнему используйте `requestSchemas.create` с
`operation: "create"` и `kind: "Form"`. Для формы с полями проверьте
`create-document-form` в `operations`, наличие одноимённой схемы в
`requestSchemas` и `supported: true` у выбранного варианта в
`documentFormWizard.presets`. Пустой `initialFields` относится к обычному
созданию объекта. Если мастер или схема отсутствуют, остановитесь.
Не подставляйте ключи полей из другой конфигурации или версии программы.

Варианты определяет Rust для объявленного документа основной конфигурации.
Оба дескриптора должны иметь версию XML 2.20, 2.21 или 2.22. Сверьте
[`xmlContext`](#контекст-designer-xml) с ожидаемыми версиями корня и владельца,
`editingProfile` и `profileOrigin`. Профиль может быть выбран по умолчанию.
В текущем шаблоне дескриптор новой формы и `Ext/Form.xml` имеют версию
2.20 даже при входном XML 2.22. Сведения о входах не подтверждают приёмку
результата платформой 1С.

| Значение `preset` | Поля | Назначение при `makeDefault: true` |
| --- | --- | --- |
| `card` | Карточка документа, включая доступные колонки табличных частей | `DefaultObjectForm` |
| `list` | Динамический список без колонок табличных частей | `DefaultListForm` |

При `NumberLength=0` оба варианта сохраняют `Date` и остальные доступные поля.
Стандартного ключа `Number` нет ни в `fields`, ни в `items.enum`. Если передать
его явно, предпросмотр вернёт `object_invalid` с `field: "fields"` и
`reason: "unknown_field"` без записи. При общем нумераторе мастер использует
длину из дескриптора документа. Если длина пропущена, значение по умолчанию
9 действует только без назначенного нумератора. Пустой элемент `NumberLength`
или некорректное значение не дают права выбрать `Number`.

**English.** With `NumberLength=0`, both presets keep `Date` and other available
fields. They omit the standard `Number` key from `fields` and `items.enum`.
Requesting it explicitly fails preview with `object_invalid`, `field: "fields"`
and `reason: "unknown_field"` before any write. For a shared numerator, the
wizard uses the length stored in the document descriptor. An omitted length
defaults to 9 only when no numerator is assigned. An empty or invalid
`NumberLength` does not enable `Number`.

Используйте точные `fields[].key` выбранного варианта. Подписи `caption`
даны на двух языках. `selected` определяет начальный выбор. Передавайте
от одного до 256 разных ключей в пределах `items.enum` и `maxItems` своей
ветви `oneOf`. Порядок на форме задаёт ядро. При неоднозначных ключах,
неоднозначном назначении или превышении лимита соответствующий вариант
не выдаётся. При запрете записи поля могут быть видны с `supported: false`.

Пример выбирает карточку и предлагает назначить её основной. Проверьте
текущее назначение `defaultForm` до подтверждения замены.

```sh
jq -e --arg preset card '
  .result as $r | $r.documentFormWizard as $w |
  $r.requestSchemas["create-document-form"].properties as $schema |
  $w.presets[] | select(.supported and .preset == $preset) |
  select($schema != null and ($r.operations | index("create-document-form"))) |
  {schemaVersion:$schema.schemaVersion.const, request:{
    operation:$schema.request.properties.operation.const, owner:$w.owner,
    name:.defaultName, preset:.preset, fields:[.fields[] | select(.selected) | .key],
    makeDefault:true, expectedDefault:.defaultForm
  }}' schema.json > request.json
```

Проверьте весь `request.json` по `result.requestSchemas["create-document-form"]`
(JSON Schema 2020-12). Схема связывает `owner`, `preset` и ключи полей.
`name` можно изменить. Идентификатор занимает до 80 единиц UTF-16, начинается
с буквы или подчёркивания, далее допустимы и десятичные цифры. Допускаются
символы основной многоязычной плоскости Unicode. Точный алфавит, занятость
имени, защиту файлов и генерацию сочетания полей проверяет предпросмотр.

`makeDefault` обязателен. При `true` копируйте `defaultForm` в
`expectedDefault` буквально, включая `null`. Пропуск эквивалентен `null`
и допустим только при отсутствии назначения либо при `makeDefault: false`.
При `false` ядро не сравнивает и не меняет назначение. При конфликте
перечитайте схему и заново согласуйте план.

```sh
jq '{request:.}' request.json | eska tools call metadata.create_preview > plan.json
jq '.result | {operation,objectId,inputs,files,directories,prepared}' plan.json
# Только после проверки плана и разрешения записи
jq '{plan:.}' plan.json | eska tools call metadata.create_apply --allow-write
```

В CLI тот же файл принимает `eska metadata create --input request.json
--dry-run --no-input --format json`. Для применения сохранённого ответа
используйте `eska metadata create --plan plan.json --no-input --format json`.

`ownerSnapshot` и `configurationSnapshot` в `documentFormWizard` содержат
SHA-256 точных байтов дескрипторов на момент чтения. Они помогают сравнить
повторные ответы. В `request` их передавать нельзя. Предпросмотр заново читает
XML. Проверьте `files[].before.snapshot` владельца, создаваемые файлы и
зависимости. Для применения передайте весь ответ без изменений. Ядро проверяет
`prepared.sourceSnapshot` и `prepared.expectedOutputSnapshot` с теми же UUID.
После создания первой формы запросите схему заново, поскольку изменился владелец.

## Свойства нового объекта

Сначала проверьте `operations` и выберите вид из `allowedKinds`.
Перечисление `requestSchemas.create.properties.request.properties.kind.enum`
описывает общий синтаксис. Например, в нём есть `Queue` и для XML 2.20,
где создать очередь нельзя. Для CLI и Tools используйте `kindOptions[].key`,
для `request.kind` и параметра `kind` в RPC — соответствующее `value`.

```sh
eska metadata object-schema --kind common-module --format json |
  jq '.result | {selectedKind, propertyScope, server: .allowedProperties.Server}'
```

```json
{
  "selectedKind": "CommonModule",
  "propertyScope": {"operation": "create", "template": null, "coverage": "partial"},
  "server": {
    "input": "propertyValues", "kind": "boolean", "required": false,
    "default": "true", "values": ["true", "false", "1", "0"]
  }
}
```

После выбора вида `allowedProperties` индексируется точным именем свойства.
Поле `input` указывает ключ внутри `request`. В `propertyValues` передавайте
строки, в том числе для чисел и логических значений. В `propertyReferences`
передавайте массивы ссылок, в `propertyTypes` — массивы ключей типов
с полями `namespace` и `name`. Для тех же входов в CLI есть `--set`,
`--reference` и `--type`. Например, этот запрос проверит создание без записи.

```sh
printf '%s\n' '{"request":{"schemaVersion":1,"request":{"operation":"create","kind":"CommonModule","name":"Helpers","propertyValues":{"Server":"true","ServerCall":"true","ReturnValuesReuse":"DuringRequest"}}}}' |
  eska tools call metadata.create_preview
```

`kind` описывает тип значения. У `boolean` и `enum` допустимые строки
перечислены в `values`, регистр значим. У `integer` и `unsignedInteger`
границы `min` и `max` включены, для беззнаковых 64-битных значений
обе границы передаются строками. `domain` уточняет область значений.
Варианты ссылок и типов для части полей доступны в `initialFields`.
`required` означает, что свойство должно быть заполнено при создании.
`default` показывает буквальное значение из шаблона Core. Значение `null`
означает, что фиксированное значение не установлено или зависит от имени.
Например, для общего модуля `Global` по умолчанию равен `"false"`,
а для `ServerCall` начальное значение неизвестно.

Область `propertyScope` ограничена созданием без объекта-образца
(`template` пропущен или равен `null`). Для копирования правила могут отличаться.

| `coverage` | Что известно |
| --- | --- |
| `partial` | Для объекта верхнего уровня подтверждены перечисленные прямые свойства в исходном шаблоне и поля, которые writer может добавить при создании. |
| `unknown` | Для этого контекста нет проверенного описания, в том числе для вложенных объектов. Сохраняются прежние `initialFields`, `requiredProperties`, `optionalProperties` и `creationVariant`, когда они применимы. |
| `complete` | В пустом каркасе при создании `Configuration` переопределения запрещены, `allowedProperties` пуст. |

При неполном покрытии пропущенные ключи нельзя считать разрешёнными.
Структурные `Name` и `uuid` через `propertyValues` запрещены, имя передаётся
в `request.name`. Предпросмотр всего запроса проверяет известные Core
ограничения, ссылки, непустые обязательные значения, уникальность и права.
Список описывает допустимые поля и формы отдельных значений в ESKA,
а не подтверждённую совместимость произвольных сочетаний в 1С. Например,
`Server` не подразумевает `ServerCall` или `Privileged`; указывайте их
отдельно только при необходимости. Нативные взаимосвязи свойств требуют
проверки в целевой платформе.
Без выбранного вида `allowedProperties` и `propertyScope` отсутствуют.

## Контекст Designer XML

В JSON-ответах `object-schema`, `create-schema`, `form-schema` и `form-properties` поле
`result.xmlContext` разделяет наблюдения из XML и настройки проекта.
Например, так можно проверить владельца перед созданием реквизита:

```sh
eska metadata create-schema --owner 'document:Заявка' | jq '.result.xmlContext'
```

```json
{
  "sourceFormat": "designer-xml",
  "rootXmlVersion": "2.20",
  "rootXmlStatus": "known",
  "targetKind": "objectDescriptor",
  "targetXmlVersion": "2.22",
  "targetXmlStatus": "known",
  "mixedXml": true,
  "configuredPlatformVersion": "8.5.4.2072",
  "compatibilityMode": "Version8_3_27",
  "compatibilityModeStatus": "observed",
  "editingProfile": "8.5.4",
  "profileOrigin": "configured"
}
```

`rootXmlVersion` читается из атрибута `version` корневого дескриптора.
Значение `targetXmlVersion` зависит от запроса.

| Запрос | `targetKind` | Источник |
| --- | --- | --- |
| `object-schema` в корне конфигурации | `null` | У создаваемого объекта пока нет файла |
| `object-schema --parent ID`, `create-schema --owner ID` | `objectDescriptor` | Физический дескриптор существующего владельца, в том числе для встроенного объекта |
| `form-schema --form ID`, `form-properties --input FILE` | `formPayload` | Корневой элемент `Form` в `Ext/Form.xml` из снимка формы |

Для формы отдельно выдаются `formDescriptorXml` (дескриптор самой формы)
и, если у формы есть родитель, `formOwnerXml` (например, документ).
Оба поля имеют вид `{"version":"2.20","status":"known"}`.
`mixedXml:true` означает, что хотя бы две из показанных версий различаются.
`false` требует совпадения всех применимых версий. Если сравнение невозможно
или отдельная цель не выбрана, значение равно `null`. Проверка локальна,
остальные файлы выгрузки не обходятся.

`rootXmlStatus`, `targetXmlStatus` и вложенные `status` имеют общие значения.

| Статус | Значение |
| --- | --- |
| `known` | Встречается в поддержанных сценариях Designer XML 2.20, 2.21 или 2.22 |
| `unsupported` | Другая числовая версия вида `N.N`, исходное значение сохранено |
| `missing` | В прочитанном XML нет атрибута `version` |
| `malformed` | Значение не соответствует формату или превышает 32 байта |
| `unavailable` | Надёжного наблюдения нет, например дескриптор вытеснен из кеша или не совпадает со снимком владельца |

При последних трёх статусах версия равна `null`. Для объекта `Command`
она недоступна, поскольку выбор между отдельным файлом и встроенным
описанием потребовал бы дополнительной проверки путей. Нечитаемый обязательный
файл и нарушение структуры XML по-прежнему приводят к ошибке команды.
В пустом каркасе `object-schema` показывает настройки проекта, версии XML
ещё недоступны. Статическая `create-schema` без `--owner` не открывает проект.
В ней обе версии и профиль недоступны, `profileOrigin` равен `unavailable`.

`configuredPlatformVersion` сохраняет серию или полную сборку из
`build.platform_version`, при отсутствии настройки возвращается `null`.
`compatibilityMode` берётся из единственного скалярного `CompatibilityMode`
корня, в расширении — `ConfigurationExtensionCompatibilityMode`.
При `compatibilityModeStatus: "observed"` сохраняется исходный токен,
включая `DontUse`. Отсутствие поля даёт `missing`, отсутствие контекста,
неоднозначное или нечитаемое значение даёт `unavailable`. В последних
двух случаях `compatibilityMode` равен `null`.

`editingProfile` обозначает каталог редактирования свойств.
Для серий 8.3.27, 8.5.1 и 8.5.4 `profileOrigin` равен `configured`.
Без настройки или при пустой строке (`fallbackMissing`) и при неизвестной серии
(`fallbackUnknown`) используется базовый каталог 8.3.27. Некорректную
настройку манифеста по-прежнему отклоняет загрузчик.

Ни профиль, ни целевая платформа не доказывают совместимость XML.
Для конкретной операции проверяйте `kinds`, `operations`, `writable`,
варианты выбранной схемы и результат предпросмотра. Например, для
`object-schema --kind queue` при недоступном виде ошибка
`object_unsupported` сохраняет `details.metadataKind` и сообщает
`error.details.xmlContext`, если схема владельца получена.
Версии конверта `schema_version` и схемы `schemaVersion` остались равны 1.

## Создать цвет палитры

В основной конфигурации с Designer XML 2.21 или 2.22:

```bash
eska metadata create --kind palette-color --name Акцент --set 'Color=#2360B6' \
  --no-input --format json
eska metadata inspect --object 'palette-color:Акцент'
```

Без `Color` создаётся чёрный цвет. Для правки используйте поле `Color` из
ответа `inspect`: `metadata check/apply` принимают ровно шесть
шестнадцатеричных цифр после `#`. В Explorer доступны тот же мастер
создания, правка в свойствах и отмена. Если задана целевая версия платформы,
она должна быть не ниже 8.5.1 для создания. Привязка и отрисовка в форме
пока не реализованы; нативный импорт ещё не проверен. Переименование и
удаление заблокированы до проверки ссылок из форм.

## Создать очередь, измерение и реквизит

В основной конфигурации с Designer XML 2.22 и целевой платформой 8.5.4
(если она задана):

```bash
eska metadata create --kind queue --name Уведомления --no-input --format json
eska metadata create --kind dimension --parent 'queue:Уведомления' \
  --name Поток --no-input --format json
eska metadata create --kind attribute --parent 'queue:Уведомления' \
  --name Сообщение --no-input --format json
eska metadata inspect --object 'queue:Уведомления'
```

Явный режим совместимости должен быть отключён или установлен на 8.5.4.
При создании очереди сохраняются стандартные начальные параметры из
контрольной выгрузки. В свойствах можно менять `Transactioned` и
`AutoProcessing`. Новые измерения и реквизиты получают проверенный шаблон
переменной строки длиной 10; правка их типов и размера порции пока закрыта.
Это операции с исходниками. Импорт, работа менеджера и обработка сообщений
в базе 1С проверяются отдельно.

## Создать объект и его реквизиты

```bash
eska metadata create --kind document --name Order --no-input --format json
eska metadata add attribute --owner 'document:Order' --name Comment \
  --type string --length 100 --no-input --format json
eska metadata add table-part --owner 'document:Order' --name Lines --no-input --format json
eska metadata add attribute --owner 'document:Order/tabular-section:Lines' --name Amount \
  --type number --digits 15 --fraction-digits 2 --no-input --format json
eska metadata create --kind form --parent 'document:Order' --name Main --no-input --format json
```

Уточняйте фактический `objectId` по результату каждой операции: его можно сразу
передать следующей команде. Для табличных частей используйте идентификатор,
возвращённый `add`, а не самостоятельно собранный путь.
Подробности типов, квалификаторов и составных типов — в
[руководстве по реквизитам](metadata-creation.md).

### Пакеты XDTO

```bash
eska metadata create --kind xdto-package --name Requests \
  --set Namespace=urn:example:requests --dry-run --no-input --format json
```

Создание пакета в основной конфигурации готовит единый план: запись в
`Configuration.xml`, дескриптор в `XDTOPackages` и пустую XML-модель
`Ext/Package.bin`. В Explorer то же действие доступно из коллекции пакетов XDTO.
Необязательное `Namespace` по умолчанию равно `urn:eska:<Имя>`; оно записывается
одинаково в оба файла. Совпадение с пространством имён другого зарегистрированного
пакета блокирует запись. Смена пространства имён у существующего пакета и
копирование с заменой пространства имён требуют миграции QName и пока не
поддерживаются. Приёмка в Конфигураторе ещё не выполнена.

Из CLI можно просмотреть типы пакета и изменить его XML-модель:

```bash
eska metadata xdto-types --object 'xdto-package:Requests'
eska metadata xdto-type-preview request.json
eska metadata xdto-type-apply request.json
```

Для предпросмотра передайте JSON с полями `schemaVersion: 1`, `objectId`,
`snapshot` из `xdto-types` и `operation`. Например:
`{"op":"add-value","name":"Код","base":"string"}` или
`{"op":"add-object","name":"Заявка"}`. Для применения добавьте к запросу
`outputSnapshot` из результата предпросмотра. Сохранение отклонит устаревшие
снимки. `set-value-base` принимает имя и новый базовый тип из списка
`availableBases`, только для простого примитивного типа без ограничений.
Существующие QName не переписываются; совместимость потребителей нужно
проверять отдельно.

`xdto-types` также показывает свойства объектных типов. Для прямого элемента
простого типа доступны `add-element` и `set-element` через тот же предпросмотр
и применение. Пример значения `operation`:

```json
{
  "op": "add-element",
  "element": {
    "owner": "Запрос",
    "name": "Описание",
    "primitive": "string",
    "lowerBound": 0,
    "upperBound": 1,
    "nillable": true
  }
}
```

`lowerBound: 0` разрешает отсутствие элемента, `nillable: true` допускает
явный nil, а `upperBound: -1` снимает верхнюю границу повторов. При правке
сохраняются XML-имя, квалификация и порядок свойств. Ссылочные, встроенные
типы, свойства с default/fixed и формы Attribute/Text не редактируются.
Интерфейс Explorer и проверка фактического обмена в 1С ещё не выполнены.

### Таблицы внешнего источника

```bash
eska metadata create --kind external-data-table --parent 'external-data-source:Remote' \
  --name Orders --set 'NameInDataSource=public.orders' --no-input
eska metadata create --kind external-data-field \
  --parent 'external-data-source:Remote/external-data-table:Orders' \
  --name Title --set NameInDataSource=display_name --set AllowNull=true --no-input
```

Дескриптор таблицы записывается в `ExternalDataSources/Remote/Tables/Orders.xml`;
поля хранятся внутри него. ESKA не подключается к внешней базе и не проверяет
физическую схему. После создания реквизитов настройте «Поля ключа» в свойствах
таблицы. Можно выбирать только поля этой таблицы. Прямой вызов редактора
позволяет задать порядок списка; Explorer сохраняет порядок выбранных ранее
полей при добавлении новых. Переключение режимов таблицы остаётся отдельной
операцией в Конфигураторе.

У таблиц с объектными данными можно настроить «Поле представления» и
«Ввод по строке», выбирая только собственные поля таблицы. Для доступной на
запись объектной таблицы можно также задать или очистить «Поле версии данных».
СУБД должна обновлять значение версии при записи; ESKA меняет только
привязку. По [описанию команды платформы 1С](https://wonderland.v8.1c.ru/blog/redaktirovanie-dannykh-vo-vneshnikh-istochnikakh/),
без привязки при интерактивной записи 1С сравнивает содержимое строки.
Выбор поля версии не меняет ключ, режим блокировок и признаки записи.

Тип поля внешней таблицы может быть простым (строка, число, дата, булево),
составным из этих четырёх, либо одиночным UUID, двоичным или ссылочным.
Для ссылки ESKA предлагает объектные таблицы того же внешнего источника.
Например, при создании поля в таблице `Orders` можно задать
`--type Type=cfg:ExternalDataSourceTableRef.Remote.Customers`.
Двоичный тип задаётся как `--type Type=xs:base64Binary`; ESKA использует
переменную длину и позволяет изменить квалификаторы в редакторе свойств.
Совместимость конкретной колонки и драйвера проверяется отдельно в 1С.

### Иерархия внешней таблицы

В объектной таблице сначала задайте единственное поле ключа, затем создайте
поле с типом ссылки на эту же таблицу. Выберите его в «Поле родителя».
Если значение для корней ещё не записано, ESKA устанавливает NULL в той же
операции. Для ключа поддерживаемого простого типа следующий выбор в
«Значение незаполненного родителя» задаёт NULL или явное значение, например
число `0`; это разные режимы.

Очистка поля родителя отключает иерархию и сохраняет ранее выбранное
значение корней. ESKA не меняет тип поля и не перенастраивает ключ
автоматически. Сохранение и отображение дерева в самой 1С проверяется
отдельно от изменения исходников.

### Таблицы-выражения

Внешняя функция с табличным результатом описывается видом таблицы
«Выражение», а не скалярной функцией. После выбора вида задайте выражение
вместо физического имени и добавьте поля результата:

```bash
eska metadata create --kind external-data-table --parent 'external-data-source:Remote' \
  --name OrdersByCustomer --set TableType=Expression \
  --set 'ExpressionInDataSource=public.orders_by_customer(&1)' --no-input
eska metadata create --kind external-data-field \
  --parent 'external-data-source:Remote/external-data-table:OrdersByCustomer' \
  --name OrderNumber --set NameInDataSource=order_number --type Type=xs:decimal --no-input
```

Explorer показывает только активное свойство привязки для выбранного вида.
Новая таблица-выражение создаётся с необъектными данными и признаком «Только чтение». Для существующей
таблицы можно изменить её выражение без изменения полей; переключение
самого вида и профиля данных пока недоступно. ESKA сохраняет выражение
как текст, не исполняет его и не проверяет на стороне СУБД.

### Измерения и ресурсы куба

После создания куба и таблицы измерения используйте эту таблицу как тип измерения:

```bash
eska metadata create --kind dimension --parent 'external-data-source:Remote/external-data-cube:Sales' \
  --name Market --type 'Type=cfg:ExternalDataSourceCubeDimensionTableRef.Remote.Sales.Markets' --no-input
eska metadata create --kind resource --parent 'external-data-source:Remote/external-data-cube:Sales' \
  --name Amount --type Type=xs:decimal --no-input
```

Explorer получает варианты из ESKA: только таблицы выбранного куба.
Ресурс поддерживает число или строку; составной тип поля таблицы измерения
может включать строку, число, дату и булево. Подключение к OLAP-источнику в этих
операциях не используется.

### Функции и процедуры внешних источников

```bash
eska metadata create --kind external-data-function --parent 'external-data-source:Remote' \
  --name Total --set 'ExpressionInDataSource=public.total(&1)' --type Type=xs:decimal --no-input
eska metadata create --kind external-data-function --parent 'external-data-source:Remote' \
  --name Sync --set 'ExpressionInDataSource=public.sync(&1)' --no-input
```

Без типа создаётся процедура. Изменение типа результата одновременно меняет
признак возврата; отдельная запись этого признака запрещена. Выражение хранится
как текст исходной СУБД. ESKA не выполняет его и не проверяет доступность функции
или совместимость аргументов. Табличные функции требуют отдельной настройки
таблицы-выражения и в этом сценарии не создаются.

### Предопределённые данные

```bash
eska metadata create --kind predefined-item --parent 'catalog:Товары' \
  --name Основной --set Code=01 --set 'Description=Основной товар' --no-input
```

Можно создать группу в иерархии групп и элементов (`--set IsFolder=true`)
и использовать её идентификатор как `--parent`. Операция проверяет имя и
формат кода по справочнику, не меняет его дескриптор и не перезаписывает
другие записи. Код и наименование существующей записи доступны через
`metadata inspect/check/apply`. Идентификатор записи не редактируется.

Для плана счетов можно указать `AccountType`, `OffBalance`, `Order` и
`AccountingFlag.<Имя>` (только для существующего признака плана).
Для плана видов расчёта доступен `ActionPeriodIsBase`. В плане видов
характеристик тип нового элемента берётся из области допустимых типов
владельца. Разрешённые параметры показываются в схеме конкретного объекта.

### Собственные объекты расширения

В расширении с назначением «Дополнение» или «Адаптация» можно создать
собственные справочники, документы, планы обмена и регистры сведений при
совместимости 8.3.11 или выше. Начиная с 8.3.13 доступны также регистры
накопления, бухгалтерии и расчёта, планы счетов, видов характеристик и
видов расчёта. Список дочерних видов зависит от владельца.
Для верхнеуровневого объекта имя начинается с `NamePrefix` расширения:
Explorer подставляет этот префикс, CLI принимает имя целиком. Заимствованные
владельцы, расширения-исправления, копирование и удаление в этом сценарии
не поддерживаются.

### Добавить модуль

Роли модуля принадлежат владельцу. Получите допустимые отсутствующие роли из
`object-schema --parent ID`, затем создайте нужный модуль:

```bash
eska metadata object-schema --parent 'document:Order' --format json
eska metadata create-module --owner 'document:Order' --role object --dry-run --format json
eska metadata create-module --owner 'document:Order' --role object --no-input --format json
eska metadata create-module --owner 'document:Order' --role manager --no-input --format json
```

У документа допускаются только `object` и `manager`, у регистра — роли из его
схемы. Без `--role` интерактивный CLI предлагает отсутствующие модули. Путь и имя
файла выбирает backend; произвольный файл создать нельзя. Модуль не имеет своего
UUID: `objectId` результата — его владелец. Повторная попытка, существующий `.bin`,
изменившиеся исходники и запрет редактирования останавливают запись.

Команда поддерживает общий формат `--input`, `--plan` и `--dry-run`. Например,
семантический запрос для ИИ:

```json
{"schemaVersion":1,"request":{"operation":"create-module","owner":"document:Order","role":"manager"}}
```

В Tools используйте ту же пару, что и для создания объекта. Передайте ID
владельца в `parent` инструмента `metadata.object_schema`. Откройте схему из
`inputSchemaFromByOperation.create-module` и проверьте `result.moduleRoles`
для этого ID. Список `operations` может не содержать `create-module`.
Подписи ролей доступны в `moduleOptions`. Если схемы или роли нет, остановитесь.

```sh
printf '%s\n' '{"parent":"document:Order"}' | eska tools call metadata.object_schema
# Если есть requestSchemas.create-module и роль manager входит в moduleRoles
printf '%s\n' '{"request":{"schemaVersion":1,"request":{"operation":"create-module","owner":"document:Order","role":"manager"}}}' |
  eska tools call metadata.create_preview > plan.json
# Только после проверки плана и согласования записи
jq '{plan:.}' plan.json | eska tools call metadata.create_apply --allow-write
```

В `owner` укажите исходный ID, в `role` — точный ключ роли. Снимки появляются
в `result.prepared` при preview. Сверьте `objectId` с владельцем, проверьте
роль в `prepared.request` и создание одного пустого файла в `files`.
Передайте весь ответ без изменений в том же проекте. После успеха
`result.snapshot` равен `prepared.expectedOutputSnapshot`, а при повторном
запросе схемы созданная роль исчезает из `moduleRoles`.

Модули управляемых форм создаются у формы, а не у её документа. Для обычных
двоичных форм создание BSL-модуля этим способом не поддерживается.

`--set PROPERTY=VALUE` задаёт проверяемое скалярное свойство; параметр можно
повторять. `--reference PROPERTY=VALUE` задаёт элементы списка ссылок:

```bash
eska metadata create --kind functional-option-parameter --name UseItems \
  --reference Use=Catalog.Items --no-input --format json
```

Ссылка должна существовать и подходить к свойству. `Name`, UUID и служебные
identity нельзя подменить через свойства. Некоторые объекты требуют дополнительных
полей, например обработчика или группы команды; они перечислены в схеме.

`--type PROPERTY=TYPE` задаёт состав типа свойства. При повторении параметра
получается составной тип; `xs:` обозначает встроенные типы, `cfg:` — типы текущей
конфигурации. Значения проверяются общим редактором типов:

```bash
eska metadata create --kind defined-type --name Identifier \
  --type Type=xs:string --type Type=xs:decimal --no-input --format json
eska metadata create --kind event-subscription --name BeforeOrderWrite \
  --type Source=cfg:DocumentObject.Order --set Event=BeforeWrite \
  --set Handler=CommonModule.Handlers.BeforeOrderWrite --no-input --format json
```

Объект `Order` и общий модуль обработчика должны существовать. CLI не создаёт
тело обработчика по имени. Для всех документов используется
`Source=cfg:DocumentObject`: backend записывает нативный `TypeSet`.
В JSON то же значение задаётся через `propertyTypes` как список
`{namespace:"http://v8.1c.ru/8.1/data/enterprise/current-config",name:"DocumentObject.Order"}`.

## Полная копия

```bash
eska metadata copy --source 'document:Order' --name OrderCopy --dry-run --no-input --format json > copy-plan.json
eska metadata copy --plan copy-plan.json --no-input --format json
```

Можно также использовать `create --kind document --template 'document:Order'`.
Копируются дочерние объекты, формы, модули и ресурсы. Собственные UUID и
идентификаторы генерируемых типов заменяются согласованно; внутренние ссылки
перенаправляются на копию. Внешние ссылки сохраняют смысл. Общие идентификаторы
классов платформы не становятся случайными UUID.

Непрозрачные ресурсы сохраняются побайтно. Исходные BOM, окончания строк,
комментарии и незатронутые фрагменты XML/BSL сохраняются.
Переписываются распознанные семантические ссылки. Произвольные строковые GUID
и динамически вычисляемые ссылки в BSL автоматически не заменяются; их смысл
проверяет разработчик.

Свойства с отдельной уникальностью нужно менять явно:

```bash
eska metadata copy --source 'http-service:Api' --name ApiCopy --set RootURL=api-copy --no-input --format json
eska metadata copy --source 'web-service:Api' --name ApiCopy --set DescriptorFileName=ApiCopy.1cws --no-input --format json
eska metadata copy --source 'http-service:Api/url-template:Route' --name AnotherRoute --set Template=/another --no-input --format json
eska metadata copy --source 'http-service:Api/url-template:Route/method:Read' --name Write --set HTTPMethod=POST --no-input --format json
```

Шаблон `Template` уникален внутри своего HTTP-сервиса, а `HTTPMethod` — внутри
своего шаблона URL. У разных владельцев одинаковые значения разрешены.
Регистр символов шаблона учитывается: `/path` и `/PATH` различаются.
Если свойство отсутствует в XML, платформа использует `Template=/*` и
`HTTPMethod=GET`; проверка коллизий учитывает эти значения. Явно заданный
пустой `Template` остаётся пустым и также не может повторяться у того же владельца.
При конфликте CLI возвращает `object_property_conflict` до записи файлов.

Копия регистра не включается автоматически в движения чужих документов.
Список `RegisterRecords` меняется отдельным проверяемым запросом
[`change.kind = references`](metadata-editing.md). Аналогично явно изменяется
состав журналов, последовательностей и подсистем.

Для метода HTTP-сервиса нужен `Handler`, для операции Web-сервиса —
`ProcedureName`, для колонки журнала — `References`. Эти поля также перечислены
в схеме выбранного вида. Новый параметр Web-сервиса получает `XDTOValueType`
со значением `xs:string`. Произвольный тип XDTO пока не имеет отдельного
редактора QName; полное копирование сохраняет исходный тип и его пространства имён.

## Запросы и планы для ИИ

Тот же запрос можно передать файлом или через stdin:

```json
{
  "schemaVersion": 1,
  "request": {
    "operation": "copy",
    "source": "document:Order",
    "name": "OrderCopy",
    "propertyValues": {},
    "propertyReferences": {},
    "propertyTypes": {}
  }
}
```

```bash
eska metadata copy --input request.json --dry-run --no-input --format json > plan.json
eska metadata copy --plan plan.json --no-input --format json
```

`--input` и `--plan` нельзя смешивать с флагами, меняющими смысл запроса.
`--format json` никогда не включает интерактивные вопросы; для скриптов также
рекомендуется явный `--no-input`. Семантический запрос ограничен 1 МиБ,
сохранённый план с перечнем файлов и фрагментами изменений — 64 МиБ.
Неизвестные JSON-поля отклоняются, включая вложенные ключи свойств и значений:
опечатка в запросе не должна превращаться в молча проигнорированную настройку.

Оболочка ответа: `{schema_version:1,result:...}` либо
`{schema_version:1,error:{kind,details}}`. Успех — exit code 0, ошибка операции —
1, ошибка синтаксиса CLI — 2. JSON операции не зависит от `--lang`.

План содержит `prepared` с запросом, снимком входов, выделенными идентификаторами
и ожидаемым снимком результата. `files` перечисляет изменения с размерами и
SHA-256; `inputs` — прочитанные зависимости; `references` — входящие ссылки
и места, требующие проверки при удалении. Большие ресурсы не вкладываются в JSON.

Применение заново вычисляет результат из семантического запроса и проверяет
снимки. Отредактировать показанный путь или список файлов, чтобы записать
произвольный файл, нельзя. Повторный `--dry-run --plan` сохраняет выделенные UUID.
После обрыва ответа сначала выполните `inspect`: мутации нельзя автоматически
повторять. Ошибка `object_committed_refresh_required` означает, что запись уже
произошла и требуется обновление сессии.

Полный сценарий создания исходников можно выполнить через `eska tools`.
[`project.new`](cli-reference.md#создание-самостоятельного-проекта) создаёт
самостоятельный проект типа «Конфигурация» в новой дочерней папке выбранного
родителя. При `workspace_enrollment_required` запись не начиналась. Сверьте
запрошенное и предполагаемое размещение в `error.details` и остановитесь.
При успехе указывайте путь из `result.root` в `--project-dir` и создайте корневую метаданную
`Configuration` через `metadata.create_preview` и `metadata.create_apply`.
`metadata.property_preview` проверяет запрос из `metadata.inspect`;
`metadata.property_apply` принимает тот же запрос и его снимок.
Для формы используйте `metadata.form_schema`, `metadata.form_preview`
и полный ответ предпросмотра в `metadata.form_apply`. Каждый вызов записи
требует `--allow-write`. Эти операции работают с Designer XML и сами не
создают информационную базу 1С.

## Изменение формы

```bash
eska metadata form-schema --form 'document:Order/form:Main' --format json
eska metadata form-edit --input form-edit.json --dry-run --no-input --format json > form-plan.json
eska metadata form-edit --plan form-plan.json --no-input --format json
```

`form-schema` по умолчанию, без `--section` и `--type-owner`, возвращает
`snapshot`, признак `writable`, узлы с их целями, текущие свойства, каталоги
видов элементов и определений. Каталоги свойств
и событий общие с просмотрщиком; они не копируются для каждого узла.
В `request.snapshot` подставляется снимок именно этой формы.

В `result.requestSchemas["form-edit"]` команды `form-schema` или `object-schema`
находится JSON Schema для всего файла `--input`. В `eska tools` передайте
JSON-объект из файла в поле `request` вызова `metadata.form_preview`. В RPC
`metadata/previewFormEdit` передаётся только внутренний `request`. Оба метода
обнаружения RPC учитывают согласованную версию API. Наличие операции в схеме
описывает формат запроса. Для записи проверьте `writable`, возможности клиента
и результат предпросмотра на текущем снимке. В RPC применение плана требует
`allowPropertyEdits:true` при инициализации.

### Проверка состояния формы

Чтобы проверить привязку или результат записи, перечитайте форму в том же
проекте. Предыдущее чтение на сервере не требуется.

```sh
eska-project metadata form-schema --form 'document:Order/form:Main' --section nodes
printf '%s\n' '{"formId":"document:Order/form:Main","sections":["nodes"]}' |
  eska tools call metadata.form_schema
```

`eska metadata form-schema` принимает тот же параметр `--section nodes` один раз.
В Tools поле `sections` необязательно и несовместимо с `typeOwnerId`.
Для выбора разделов версия 1 принимает только `["nodes"]`
с точным регистром. Пустой массив, повтор раздела, строка, `null` и другие
разделы дают `invalid_field` до вызова компонента. Повтор ключа входного
объекта даёт `invalid_json`. Без выбора возвращается полная схема без метки.

В JSON с `schema_version: 1` частичный `result` содержит ровно восемь полей.
Метка `projection: {"version":1,"sections":["nodes"]}` сопровождает семь полей
из того же чтения полной структуры — `schemaVersion: 1`, `form`, `path` с
`encoding` и `value`, `snapshot`, `xmlContext`, `writable` и весь массив `nodes`.
Сохраняются порядок, цели, родители, значения, квалификаторы, причины запретов
и доступность каждой строки. Каталоги, схемы запросов, оформление и дополнительные
варианты выбора пропущены. Из пропуска нельзя заключать, что данных нет или
они не изменились.

В `tools list` проверьте `inputSchema.properties.sections.items.enum` и
`projection.version` записи `metadata.form_schema`. Её `outputSchema`
описывает полный ответ и проекции. Каталог локальный, поэтому проверьте и фактическую
метку ответа. Лимит Tools остаётся 8 МиБ на каждый поток компонента.
Превышение лимита даёт `component_output_too_large`, а полный ответ вместо
проекции в пределах лимита даёт `invalid_backend_response`. Автоматического
повтора без `sections` нет. Если полная схема не помещается в лимит,
получите её через `eska metadata form-schema --form ID --format json`.
Указатели `projection.catalogsFrom.pointers` относятся к полному ответу
с тем же `--project-dir`, `project` и `formId` без `sections` и `typeOwnerId`.

Сверяйте источник, `form`, `path`, версию XML, полный `target` и привязку.
`snapshot` — SHA-256 байтов `Form.xml`, включая BOM и окончания строк.
При том же снимке могут измениться проект, типы, зависимости или права.
Даже при `writable: true` у формы и свойства запись может запрещаться
средой или сессией. Для правки нужны свежие данные и
[проверка конкретного плана](tools-preview-apply.md). Помимо полной схемы,
можно получить [свойства узла](#свойства-одного-узла-или-вида) и
[типы одного объекта](#составные-типы-реквизитов-формы). Режим чтения RPC
`metadata/formEditSchema` по-прежнему определяется его собственными параметрами.

### Свойства одного узла или вида

Для чтения каталога одного вида используйте `metadata.form_properties`
(`effect: "read"`, `requiresAllowWrite: false`). В `tools list` проверьте
`discovery.version: 1`. Передайте `formId` из `metadata.list` и ровно один
селектор. В workspace передавайте прежний `project` в Tools или `--project` в CLI.
Оба варианта разрешают реальную форму в указанном проекте.

```sh
printf '%s\n' '{"formId":"document:Order/form:Main","target":{"kind":"element","id":5},"property":{"source":"property","name":"Visible"}}' |
  eska tools call metadata.form_properties
printf '%s\n' '{"formId":"document:Order/form:Main","nodeKind":"InputField","property":{"source":"property","name":"TitleLocation"}}' |
  eska metadata form-properties --input - --format json
```

- В `target` скопируйте всю цель из `metadata.form_schema` с `sections:["nodes"]`.
  Корень задаётся как `{"kind":"root"}`. Для `element` требуется целочисленный
  `id` в диапазоне i64, включая ноль и отрицательные значения. Не округляйте его
  через float. Для `attribute`, `command` и `parameter` укажите точное `name`.
  У колонки это полное имя в цели `attribute`.
- В `nodeKind` передайте точный вид из `inputSchema.$defs.nodeKind.enum`,
  например `Form`, `InputField`, `Table`, `Attribute`, `Column`, `Command` или `Parameter`.
  В ответе нет `node`. Каталог вида не сообщает, существует ли экземпляр
  и доступно ли ему конкретное изменение.
- Необязательный фильтр `property` задаётся парой `source` и `name`.
  Допустимы `property`, `qualifier`, `name`, `kind`, `event`. Сравнение точное,
  с учётом регистра. Например, для `UserVisibility` XML-имя равно `UserVisible`.
  Фильтр возвращается в ответе. Неизвестная пара даёт `catalog: []` и две
  пустые карты подписей. Без фильтра возвращается весь каталог одного вида.

Успешный `result` содержит `schemaVersion: 1`, `discoveryVersion: 1`, `form`,
`path`, `snapshot`, `xmlContext`, `writable`, `nodeKind`, `catalog`,
`propertyCaptions` и `choiceCaptions`. При запросе цели `node` сохраняет
родителя, привязки, квалификаторы, все строки свойств и причины запретов.
Фильтр сужает только каталог и подписи. Сверяйте ключи по паре
`(namespace, name)` и сохраняйте повторы. Отсутствие строки не подтверждает
ни текущее значение, ни возможность её создания. В записи каталога нет
признака доступности для записи.

Подписи для `ru-RU` и `en-US` ищут по `id` записи, для варианта также по
токену из `values` этого вида. Например, у `TitleLocation` вариант `Auto`
есть для `InputField` и отсутствует для `Table`. В запрос передают токен.
Пустой список у перечисления не подтверждает ни одного варианта.
Для логического `Visible` доступны текстовые значения из `discovery.booleanText`.
Не записывайте платформенные умолчания автоматически. Списки типов, схемы
запросов и дерево в ответ не входят. Для известного справочника или документа
запросите [типы одного объекта](#составные-типы-реквизитов-формы).
Если нужны другие типы или правила размещения, запросите полную схему
или остановитесь.

### Как проверить свойство формы

1. Проверьте `result.writable` и выберите узел по `target`. В
   `nodes[].properties[]` видны и данные, которые ядро умеет только прочитать
   и сохранить при правке соседнего свойства. При такой правке оно оставляет
   исходные байты нетронутыми. Не собирайте XML заново из JSON и не отправляйте
   все прочитанные свойства обратно через `setProperty`.
2. Для существующего свойства проверьте `writable` самой строки. Для записи
   XML-элемента найдите в `elementKinds` или `definitionKinds` каталог именно
   этого вида узла, строку с `source:"property"` и точным `name` из
   `property.key`. Пространство имён ключа должно быть
   `http://v8.1c.ru/8.3/xcf/logform`. Поле `id` каталога может отличаться от
   XML-имени. Для ещё не заданного свойства берите имя из каталога.
3. Проверьте конкретную операцию через `form-edit --dry-run` или
   `metadata.form_preview`. Даже при `writable:true` важны значение, структура,
   зависимости и снимок. Например, для `Table.Visible` допустим текст `true`,
   `false`, `1` или `0`. Значение `perhaps` даёт `invalid_boolean`.
   Пустой массив `values` у перечисления не подтверждает ни одного варианта.
   Успешный preview сам по себе не доказывает, что платформа примет значение.

У существующих `Table.RowFilter`, `Period`, `TopLevelParent` и у свойства
из другого пространства имён, даже одноимённого с `Visible`, строка содержит
`writable:false` и `reason:"unverified_property"`. Попытка `setProperty` или
`removeProperty` для такого ключа возвращает `form_invalid` с
`details.field:"property"` и `details.reason:"unverified_property"`.
Это относится и к повторной проверке сохранённого плана. Для отсутствующего
неизвестного ключа создание отклоняется с `unknown_property`, а удаление
по-прежнему ничего не меняет.

Другие причины недоступности строки включают `duplicate_property` для
неоднозначного ключа, `unsupported_value` для неподдерживаемого представления
и `structural_property` для контейнера `Events`. Права на форму проверяются
отдельно. Для событий используйте `setEvent`. Строка каталога с
`source:"qualifier"` адресует атрибут, например `DisplayImportance`.
У операций со связями выбора, `UseAlways` и условным оформлением свои условия.
Перенос и копирование поддерева могут сохранить непрозрачный XML. Вставка
фрагмента через `pasteElements` не подтверждает допустимые значения его свойств.

Например, так можно увидеть неподтверждённые ключи вместе с адресами узлов
на копии проекта.

```bash
eska metadata form-schema --form 'document:Order/form:Main' --format json |
  jq '.result.nodes[] | .target as $target | .properties[] |
      select(.reason == "unverified_property") | {target: $target, key: .property.key}'
```

### Привязка события к существующей процедуре

По умолчанию `setEvent` меняет только привязку в XML. Можно поставить имя
процедуры, которую напишут позже. Если пропустить `handler` или передать
`null`, команда снимет привязку. Повторное снятие ничего не записывает.
Обычный `setEvent` сам по себе не читает BSL.

Для проверки существующего обработчика найдите ветку `setEvent` в
`result.requestSchemas["form-edit"].$defs.formOperation.oneOf` ответа
`object-schema` без родителя или полной `form-schema`. Если в её `properties`
нет `requireExisting` типа `boolean`, остановитесь. В Tools можно получить
[схему запроса и снимок формы раздельно](tools-preview-apply.md#как-проверить-обработчик-перед-привязкой-события).
Схема согласованной версии RPC не изменилась.

Пример одной операции в `request.operations` для формы с процедурой `OpenCard`.

```json
{"kind":"setEvent","target":{"kind":"root"},"event":"OnOpen","handler":"OpenCard","requireExisting":true}
```

| Событие корня формы | Директива процедуры | Число параметров |
| --- | --- | --- |
| `OnOpen` | `&НаКлиенте` или `&AtClient` | 1 |
| `OnCreateAtServer` | `&НаСервере` или `&AtServer` | 2 |

При `requireExisting: true` обязательно простое имя. CLI ищет единственное
завершённое объявление процедуры без учёта регистра в `Ext/Form/Module.bsl`
владельца формы. Путь передать нельзя. Имена процедуры и параметров могут
отличаться от шаблонных. Поддержаны простые параметры без `Знач` / `Val`
и значений по умолчанию. Допускаются обычные области. Модули с условной
компиляцией, аннотациями расширения и неподдержанными директивами, проекты
расширений и привязки с `callType` отклоняются. Проверка объявления не
подтверждает компилируемость тела процедуры или её поведение в клиенте.

План включает путь модуля в `inputs` и его точные байты в расчёт
`prepared.sourceSnapshot`. Изменение даже одного комментария требует нового
предпросмотра. Перед записью команда повторно проверяет входы под блокировкой
и изменяет только `Form.xml`. Даже при уже установленной привязке проверка
процедуры остаётся обязательной. Значение `false` равносильно пропуску поля
и в подготовленный план не попадает.

### Операции над элементами и данными формы

В этом примере новая группа содержит поле ввода.

```json
{
  "schemaVersion": 1,
  "request": {
    "form": "document:Order/form:Main",
    "snapshot": "СНИМОК ИЗ form-schema",
    "operations": [{
      "kind": "addElement",
      "parent": {"kind": "root"},
      "element": {
        "kind": "UsualGroup", "name": "Totals",
        "children": [{"kind": "InputField", "name": "Amount"}]
      }
    }]
  }
}
```

Для рабочего поля также создайте реквизит формы и задайте `DataPath`.
Поддержаны `addElement`, `copyElement`, `moveElement`, `remove`, `setProperty`,
`removeProperty`, `setEvent` и `addDefinition` для реквизитов, команд и параметров.

Для `{"kind":"setUseAlways","path":"Объект.Клиент","enabled":false}` возьмите
точное имя пути из `useAlwaysPaths` или `listUseAlwaysPaths`. В RPC эти данные
запрашиваются через `includeUseAlways` с API 1.127.

Для `setChoiceLinkSource` возьмите `target`, `parameter` и один из `sources`
из записи `choiceLinks`. Выбранное значение передайте в `source`.
`removeChoiceLink` принимает только `target` и `parameter` записи с
`removable:true`. Для `addChoiceLink` возьмите `target` и `parameter` из записи
`choiceLinkAdds`, а для `source` выберите одно из её значений `sources`.
Для добавления и удаления связи отправляйте по одной операции в запросе.
В RPC для этих каталогов нужны `includeChoiceLinks` с API 1.129 и
`includeChoiceLinkAdds` с API 1.130.

Для работы с несколькими элементами доступны `groupElements`, `ungroupElements`,
`moveElements` и `copyElements`. В `targets` передайте от 1 до 1024 разных
целей вида `{"kind":"element","id":3}`. Для группировки выберите как минимум
двух смежных соседей, задайте `name` новой группы и
`group` со значением `Horizontal` или `Vertical`. Для переноса и копирования
укажите `parent` и при необходимости `before`. Перенос сохраняет порядок
выделения из исходного дерева.

`pasteElements` требует `parent`, готовую XML-строку `fragment` и объект
`bindings`. Поле `before` необязательно. Источник фрагмента — поле `xml`
ответа [RPC metadata/formClipboard](ide-protocol.md#api-158-составные-операции-над-элементами-формы)
с API 1.58. В CLI и Tools отдельной команды экспорта нет. Укажите в `bindings`
все требуемые соответствия `data`, `commands` и `handlers`. Пустые словари
можно опустить. При отсутствии привязок передайте `"bindings":{}`.

Колонка табличного реквизита адресуется как `{"kind":"attribute","name":"Rows.Amount"}`.
`{"kind":"renameAttribute","target":{"kind":"attribute","name":"Rows"},"name":"Entries"}`
переименовывает собственный реквизит верхнего уровня и обновляет начало явных
привязок `DataPath` элементов, сохраняя идентификатор, колонки и остальной XML.
При совпадении имени с другим реквизитом, употреблении имени в BSL модуля
формы или неоднозначном использовании в XML план отклоняется. Проверка видит
идентификаторы и строковые литералы в модуле формы. Вычисляемые в BSL имена
реквизитов требуют отдельной проверки.
`before` позволяет вставить элемент перед выбранным соседом.
Один запрос содержит не более 1024 операций; пустой список проверяет снимок
и возвращает `changed:false` без записи.

Локальные ID выделяет ядро и возвращает в `assignedIds`. Не задавайте их вручную
при создании. Перемещение сохраняет identity; копирование выделяет новые ID
и обновляет внутренние ссылки. Удаление проверяет зависимости в форме и её модуле.
План перечисляет эти входы в `inputs`; `prepared.sourceSnapshot` включает их
содержимое. Изменение модуля между проверкой удаления и записью даёт конфликт.
Форму целиком копирует обычная команда `copy`, включая модуль и ресурсы.

## Удаление и восстановление

```bash
eska metadata delete --object 'document:OrderCopy' --dry-run --no-input --format json > delete-plan.json
eska metadata delete --plan delete-plan.json --no-input --format json
```

При прямом неинтерактивном удалении нужен `--yes`. Он подтверждает намерение,
но не обходит ссылки. `--force` отдельно разрешает удаление с обнаруженными
входящими ссылками; оставшиеся ссылки не исправляются молча.
В интерактивном режиме перед записью показывается план и требуется `y/n` или `д/н`.

Общий журнал хранит исходные и новые байты многофайловых операций, обычного
изменения свойства и его Undo/Redo. Пока требуется восстановление, другие
операции записи заблокированы. Если исходники и каталог журнала расположены на
разных файловых системах, одиночная запись использует временный файл рядом с
XML и сохраняет журнал до завершения операции. После прерывания процесса
восстановление удаляет принадлежащий операции неполный временный файл и
возвращает исходные байты. Если операция уже отмечена завершённой, новые байты
сохраняются. Занятое имя, символическая ссылка или чужое содержимое временного
файла не разрешают его перезапись или удаление.
Проверка доступна даже если прерванное создание ещё не оставило читаемый
`Configuration.xml`:

```json
{"schemaVersion":1,"action":"inspect"}
```

```bash
eska metadata recover recovery.json --format json
```

Для восстановления передайте `action: "restore"` и `snapshot` из проверки.
Файлы, изменённые пользователем после прерывания, не затираются; конфликт требует
разбора. Завершённая операция при восстановлении только очищает журнал.
Скалярный Undo/Redo не заменяет удаление объекта и проверку зависимостей.

Команды меняют исходники. Применение к тестовой базе — отдельная операция.
Результаты и ограничения платформенной проверки описаны в
[отчёте нативной приёмки](measurements/metadata-authoring-native-2026-11-16.md).


### Условное оформление формы

`form-schema` возвращает `conditionalAppearance` с правилами, поддерживаемыми
параметрами и операторами. Запрос `setConditionalAppearance` задаёт итоговый
порядок правил. `original` — индекс существующего правила в текущем снимке.
Значение `null` добавляет правило, отсутствие ранее существовавшего индекса
в списке удаляет правило. Для существующего правила секция со значением `null`
сохраняется в исходном виде. Не отправляйте изменения секции, которая вернулась
как `null`. В Designer XML правила этой формы хранятся в
`Attributes/ConditionalAppearance`.

Пример операции для формы с реквизитом `Amount` и элементом `AmountField`:

```json
{
  "kind": "setConditionalAppearance",
  "rules": [{
    "original": null,
    "enabled": true,
    "fields": [{"name": "AmountField", "enabled": true}],
    "conditions": [{
      "kind": "comparison",
      "enabled": true,
      "field": "Amount",
      "operator": "Less",
      "operand": {"kind": "number", "value": "0"}
    }],
    "format": [{
      "parameter": "foreground",
      "enabled": true,
      "value": {"kind": "color", "value": "#CC0000"}
    }]
  }]
}
```

Для существующих правил сначала получите их порядок и снимок, затем добавьте
правило в конец списка. Проверьте через `form-edit --dry-run` и примените
сохранённый план. Смена исходника делает план недействительным. Ссылки в
условиях и оформляемых полях учитываются при удалении реквизита или элемента.

### Условное оформление динамического списка

`dynamicListAppearance` в ответе `form-schema` перечисляет динамические списки
по имени реквизита. `fields` содержит поля, найденные в колонках формы и в
описании полей запроса списка. `appearance` возвращает правила именно этого
списка. Для него используйте `setListConditionalAppearance` с ключами
`attribute` и `rules`. Поля правила указываются по пути поля в запросе списка,
например `Номер` или `Контрагент.ИНН`. Остальные настройки запроса, отбор,
сортировка и пользовательские настройки сохраняются.

Для `InList`, `NotInList`, `InListByHierarchy` и `NotInListByHierarchy` можно
передать `operand` с `kind: "values"` и массивом типизированных значений.
Например, для списка двух чисел используйте
`{"kind":"values","value":[{"kind":"number","value":"10"},{"kind":"number","value":"20"}]}`.
Доступны строка, число, булево, дата и ссылка на значение метаданных.
Дата передаётся как `YYYY-MM-DDThh:mm:ss`. Тот же формат условий поддерживают
правила формы. В импорте сохраняются оригинальные XML-секции нераспознанного
формата, а типизированные списки записываются в формате выгрузки 1С.

### Составные типы реквизитов формы

`typeOptions.choices` в `form-schema` возвращает типы с XML-ключом `key`
и видом записи `member` (`Type` или `TypeSet`). Для примитивных типов
в `qualifier` указаны группа квалификаторов и её значения по умолчанию.
`typeOptions.limits` содержит платформенные пределы длины и точности.

Чтобы получить варианты одного объекта без общего каталога, сначала найдите
его точный корневой ID справочника или документа через `metadata.list`.
Берите `result.objects[].id.objectId`. Если нужного объекта на странице нет,
передайте `nextAfter` в `after` следующего запроса списка, пока курсор не пуст.
ID реквизита, табличной части или другого вложенного объекта
для этого запроса не подходит. Выбранный объект может отличаться от владельца формы.

```sh
printf '%s\n' '{"kind":"catalog","search":"Товары","limit":50}' |
  eska tools call metadata.list
eska metadata form-schema --form 'document:Order/form:Main' --type-owner 'catalog:Товары' --format json
printf '%s\n' '{"formId":"document:Order/form:Main","typeOwnerId":"catalog:Товары"}' |
  eska tools call metadata.form_schema
```

В CLI `--type-owner` несовместим с `--section`. В Tools передайте `formId`
и `typeOwnerId` без `sections`. Необязательное поле `project` выбирает
участника workspace, как в `metadata.list`. Сохраняйте один проект во всех чтениях.
Несуществующий ID справочника или документа даёт `unknown_object`.
Tools отклоняет вложенный ID или неподдержанный вид с `invalid_field`.
Прямой CLI возвращает `form_invalid` для вложенного ID и для объявленного
объекта неподдержанного вида.

Частичный `result` содержит ровно `schemaVersion`, `form`, `path`, `snapshot`,
`xmlContext`, `writable`, `typeOptions` и
`projection: {"version":1,"sections":["typeOptions"],"typeOwnerId":"catalog:Товары"}`.
`typeOptions` сохраняет структуру полного ответа, включая `limits` и `qualifiers`.
`choices` содержит только семейства выбранного объекта в исходном порядке,
с теми же `key`, `member`, подписями `ru-RU` и `en-US` и квалификаторами.
Пропущенные узлы и каталоги не означают, что соответствующих данных нет.

В `tools list` проверьте поддержку `typeOwnerId` и
`projection.typeOptionsFrom`. Его поля `tool`, `field: "typeOwnerId"`, `ownerFrom`,
`pointer` и `omit` описывают получение вариантов и источник ID. Проверяйте
также фактическую метку `result.projection`, включая выбранный ID. Если старый
компонент не распознаёт параметр и завершает разбор аргументов с кодом 2, Tools возвращает
`component_incompatible` с `details.reason: "unsupported_option"`. Успешный
ответ компонента без точной проекции даёт `invalid_backend_response`.
Лимит Tools остаётся 8 МиБ на поток. Автоматического повтора с полной схемой нет.
Полное чтение без параметров, проекция `nodes`,
`metadata.form_properties` и RPC сохраняют прежний контракт.

Это чтение не расширяет доступные операции записи. Сверьте `form`, `path`,
`xmlContext`, `snapshot` и `writable` с актуальными данными формы. Снимок XML
не фиксирует изменения типов проекта и прав. Перед записью нужен свежий
предпросмотр существующего `form-edit` с проверкой зависимостей.
Проекция типов не содержит `requestSchemas`. Получите схему запроса через
`metadata.object_schema` или полное чтение формы.

Передавайте все выбранные типы и группы квалификаторов в `Record` свойства
`Type`. Для этого подходят `addDefinition` при создании реквизита и
`setProperty` при редактировании. Ссылки на конкретные метаданные проверяются
по конфигурации. Составные типы принимают несколько записей `Type` и `TypeSet`
с разными ключами.

## Каталог редактирования 8.5.4

Если в настройках сборки указана линейка `8.5.4` или её сборка, редактор
предлагает `Version8_5_4` в полях, использующих перечисление `CompatibilityMode`.
Подпись значения доступна в ru-RU и en-US. Условия выбора профиля и результаты
проверки на демобазе описаны в [каталоге платформы](platform-catalog.md#каталог-редактирования-854).


## Создание WS-ссылки и замена контракта

```sh
eska metadata create --kind ws-reference --name Example --format json --no-input
eska metadata ws-reference --object ws-reference:Example
eska metadata ws-reference-preview request.json --wsdl ./example.wsdl
eska metadata ws-reference-apply request.json --wsdl ./example.wsdl
```

Первая команда создаёт пустой контракт вместе с дескриптором. Для предпросмотра
запишите в `request.json` объект
`{"schemaVersion":1,"objectId":"ws-reference:Example","snapshot":"…"}`;
`snapshot` возьмите из результата `ws-reference`. Просмотрите службы, порты и
изменения операций. Для применения добавьте поле `outputSnapshot` из результата
предпросмотра и укажите тот же WSDL. Если поменялся исходник или входной файл,
повторите предпросмотр. Наличие токенов не подтверждает совместимость с
платформой: импорт и использование контракта нужно проверить в 1С.

Поддерживается локальный самодостаточный WSDL 1.1 в UTF-8 размером до 4 МиБ.
Ссылки на внешние WSDL/XSD не разрешаются. URL, указанные как адрес SOAP-сервиса,
сохраняются в контракте, но ESKA их не вызывает. Дескриптор, включая
`LocationURL`, остаётся без изменений. Если прежний контракт использует
соседние файлы, замена отклоняется без их удаления.


## Общая картинка со статическим PNG

```sh
eska metadata create --kind common-picture --name Logo --format json --no-input
eska metadata common-picture --object common-picture:Logo
eska metadata common-picture-preview request.json --png ./logo.png
eska metadata common-picture-apply request.json --png ./logo.png
```

В запросе `request.json` укажите `schemaVersion: 1`, `objectId: "common-picture:Logo"`
и `snapshot` из команды просмотра. Для применения добавьте `outputSnapshot`
из предпросмотра. При первом добавлении обёртка `Ext/Picture.xml` и PNG
записываются одним планом; при замене уже существующего PNG обёртка
остаётся побайтно прежней. Существующий UUID и ссылки из форм не меняются.
Повтор с тем же PNG не переписывает файл. Если изменился какой-либо ресурс
до подтверждения, получите новый предпросмотр.

Предназначено для собственных общих картинок основной конфигурации. PNG
должен быть статическим и корректно декодироваться; предел файла 4 МиБ,
стороны 4096 пикселей и всего 4 194 304 пикселя. SVG, ZIP-варианты,
заимствованная картинка и явная очистка не преобразуются в PNG.
Проверка отображения в Explorer не заменяет импорт и обратную выгрузку в 1С.

## Интерфейс для ИИ-агентов: ESKA Tools

Это CLI с машиночитаемым каталогом, не MCP-сервер. Команда `eska tools list`
работает без проекта и без запуска остальных компонентов. В
`result.tools` она возвращает имена, схемы входа и эффект каждого вызова:
`read`, `preview` или `write`. Пишите только через явно выбранную
операцию с флагом `--allow-write` и после согласования изменения с пользователем:
флаг не заменяет это согласование.

Вызов читает один JSON-объект из stdin и возвращает один JSON-ответ в stdout.
Проект выбирается стандартным `--project-dir`, участник workspace — полем
`project`. При успехе ответ содержит `result`, при ошибке — `error` и ненулевой
код процесса. Версия конверта — `schema_version: 1`. Для создания, правки формы,
изменения свойства и прямых прав роли каталог описывает [переход от preview к apply](tools-preview-apply.md),
включая схемы ответов, лимиты и действия при ошибках. При
`error.details.writeOutcomeUnknown: true` остановитесь и проверьте состояние
проекта. Если запись уже подтверждена, повторять её нельзя.

Пример из корня уже подключённого проекта:

```sh
eska tools list
printf '%s\n' '{"kind":"catalog"}' | eska tools call metadata.object_schema
printf '%s\n' '{"kind":"catalog","search":"Клиенты"}' | eska tools call metadata.list
printf '%s\n' '{"objectId":"catalog:Клиенты"}' | eska tools call metadata.inspect
```

Для редактирования свойств используйте [контракт поля](metadata-editing.md#как-собрать-запрос-из-discovery)
из `metadata.inspect`. Инструмент `metadata.property_types` читает кандидатов
для смены типа или состава типов. `metadata.property_choices` читает ссылки
и варианты типизированного значения. Оба принимают `request` с точным
путём поля. Для типизированной ссылки добавьте `request.key`.
Проверку выполняет `metadata.property_preview`.

Для [прямых прав одной роли](tools-preview-apply.md#прямые-права-одной-роли)
передайте `objectId` и `roleId` в `metadata.role_rights`. Используйте схемы
из `result.discovery.requestSchemas`. Только у этой пары preview и apply
версия workflow равна 2. Сохраните исходный запрос и после согласования
добавьте в него `outputSnapshot` из preview.

Четыре операции чтения возвращают [контекст XML](#контекст-designer-xml).
У `metadata.object_schema` необязательны поля `parent` и `kind`.
Например, `{"kind":"common-module"}` возвращает
[свойства нового объекта](#свойства-нового-объекта).
`metadata.form_schema` требует `formId`. Для [проверки состояния формы](#проверка-состояния-формы)
можно добавить `"sections":["nodes"]`. Для [свойств одного узла или вида](#свойства-одного-узла-или-вида)
используйте `metadata.form_properties`. Для выбора типа дочернего элемента
вызовите `metadata.create_schema` с обязательным `owner` и необязательным
`kind` (`attribute`, `dimension`, `resource` или `table-part`).

Для [всех видов полей регистра сведений или накопления](metadata-creation.md#виды-полей-регистра-за-один-запрос)
передайте `allKinds: true` без `kind`. Это операция чтения. Она не требует
`--allow-write`. Пример выводит только доступные для создания виды и их типы.

```sh
printf '%s\n' '{"owner":"information-register:ИсторияЦен","allKinds":true}' |
  eska tools call metadata.create_schema |
  jq '.result as $s | $s.kindOptions[] | select(.writable) |
      {kind: .value, types: $s.typeSets[.typeSet]}'
```

Выберите `kind` из `availableKinds`. Проверяйте `capabilities.primitiveTypes`
и `referenceIds` именно его набора.
Если `allKinds` отсутствует или равно `false`, сохраняется одиночная схема.
У регистра без явного `kind` она описывает только ресурс. Каталог Tools
описывает локальный CLI. Для работы со старой парой запрашивайте каждый
вид отдельно через `kind`. Для общего ответа проверяйте наличие
`kindRequired: true`, `kindOptions` и `typeSets` у самого результата.
Поля создаёт `metadata add`. Для [строки или числа в реквизите либо колонке](metadata-creation.md#строка-или-число-через-tools)
собственного справочника или документа XML 2.20 используйте `kind: "attribute"`
и только варианты из `result.requestSchemas.add`. Передайте все квалификаторы
в `metadata.add_preview`, затем согласованный план в `metadata.add_apply --allow-write`.
Для [измерения](metadata-creation.md#измерение-регистра-накопления)
и [реквизита регистра накопления](metadata-creation.md#реквизит-регистра-накопления)
доступны также `metadata.add_preview` по схеме `result.requestSchemas.add`
из запроса с явным `kind`
и `metadata.add_apply` с полным планом и `--allow-write`.
Для реквизита накопления со ссылкой выберите один ID перечисления.
У `Turnovers/Automatic` с одним `PriorDate` проверьте ветки `types.items.oneOf`.
Передайте ровно один элемент в `types` — `{"kind":"date","fractions":"date"}`,
`{"kind":"boolean"}` или `{"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false}`.
Используйте только вариант, который предлагает текущая схема реквизита.
[Условия профиля и снимки](metadata-creation.md#реквизит-регистра-накопления)
одинаковы для Tools, CLI и RPC.
Инструмент `metadata.create_preview` относится к другой
операции, структурному созданию объектов через `metadata.object_schema`.

```sh
printf '%s\n' '{"owner":"document:Заявка","kind":"attribute"}' |
  eska tools call metadata.create_schema | jq '.result.xmlContext'
```

Для нового реквизита регистра укажите `owner` вида
`information-register:ИсторияЦен` и `kind: "attribute"`. Например, тип
«Булево» можно выбрать при `writable: true` и наличии `boolean` в
`capabilities.primitiveTypes[].default.kind`. Для прямого типа `number`
у [периодического регистра](metadata-coverage.md#число-в-реквизите-периодического-регистра)
возьмите `digits`, `fractionDigits` и `nonNegative` из одной записи
`capabilities.numberQualifiers`. Для [ссылки на план видов характеристик](metadata-coverage.md#ссылка-на-пвх-в-реквизите-периодического-регистра)
проверьте `writable` и возьмите `chart-of-characteristic-types:Имя` из
`references[].object` результата `metadata.create_schema`. Для [перечисления](metadata-coverage.md#ссылка-на-перечисление-в-реквизите-периодического-регистра)
так же проверьте `writable` и найдите `enum:Имя` в этом списке. Для просмотра
и применения плана дочернего элемента используйте [`metadata add`](metadata-creation.md).

Для [независимого месячного регистра XML 2.20](metadata-coverage.md#ссылка-на-документ-в-реквизите-периодического-регистра)
с тремя выключенными флагами смотрите `references` даже при пустом
`capabilities.primitiveTypes`.
При `writable=true` передайте один найденный `document:Имя` в
`metadata add attribute --type reference --reference 'document:Имя'`
вместе с владельцем и именем поля. Для [участника ЭДО](metadata-coverage.md#участники-эдо-в-секундном-регистре)
выберите один `defined-type:УчастникЭДО`. Передача двух отдельных
`catalog:Имя` не создаёт ссылку на определяемый тип.

Для [формы документа](#мастер-формы-документа) используйте тот же инструмент
`metadata.object_schema` с ID документа в `parent` и `kind: "form"`.
В каталоге `metadata.create_preview` поле `discoveryFrom` указывает на
варианты мастера. Для [модулей](#добавить-модуль) и мастера используйте
`discoveryFromByOperation`. Поле `inputSchemaFromByOperation` связывает каждую операцию
с её схемой. Прежнее `inputSchemaFrom` указывает на `create`. Каталог принадлежит
`eska`, а живой ответ даёт `eska-project`. При разных версиях компонентов
проверяйте наличие схемы в ответе, даже если в каталоге есть ссылка.

Создание объекта верхнего уровня выполняется в два вызова.
Вход для `metadata.create_preview` берётся
из `result.requestSchemas.create` операции `metadata.object_schema` и
передаётся внутри поля `request`. Изменения в `result.files` нужно проверить
до записи. Передайте весь ответ предпросмотра в поле `plan`, без подмены или
пересборки:

```sh
printf '%s\n' '{"request":{"schemaVersion":1,"request":{"operation":"create","kind":"Catalog","name":"Клиенты"}}}' |
  eska tools call metadata.create_preview > plan.json
# После проверки плана и согласования записи:
jq -n --slurpfile plan plan.json '{plan: $plan[0]}' |
  eska tools call metadata.create_apply --allow-write
```

На пустом каркасе сначала подготовьте и примените создание объекта вида
`Configuration`. Каталог `tools list` показывает только поддержанные операции
этого интерфейса, а не все команды ESKA. Обычный CLI остаётся доступен и не
меняет поведения.

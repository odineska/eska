# Как применять изменения через ESKA Tools

Вызовите [`eska tools list`](metadata-authoring.md#интерфейс-для-ии-агентов-eska-tools).
В `result.tools[]` у каждой пары preview и apply есть `workflow`,
`outputSchema`, `errorSchema`, `limits` и `outcomes`. Это дополнительные поля
каталога. Формат вызова, `inputSchema`, `inputSchemaFrom`, версия конверта
`schema_version: 1` и ответы `tools call` сохранены.

## Как собрать запрос

У создания, добавления полей, формы и свойства действует `workflow.version: 1`.
У [прямых прав роли](#прямые-права-одной-роли) действует `workflow.version: 2`.
Клиент с поддержкой только версии 1 пропускает новую пару.
Используйте обе записи с одинаковым `workflow`, эффектами `preview` и `write`
и тем же выбором проекта (`sameProject`, включая `--project-dir` и `project`).
Каталог описывает локальный `eska`. При `backendNegotiated: false` версия
и возможности запущенного отдельно `eska-project` ещё не проверены.
Если отсутствует связка, схема, обязательный снимок или поддержка поля,
остановитесь. Не выводите маршрут записи из имени команды.

| `previewTool` | Откуда взять схему значения `request` | `applyTool` | Что передать |
| --- | --- | --- | --- |
| `metadata.create_preview` | `metadata.object_schema` → `/result/requestSchemas/create` | `metadata.create_apply` | `plan` со всем ответом preview |
| `metadata.create_preview` для `create-document-form` | `metadata.object_schema` → `/result/requestSchemas/create-document-form` | `metadata.create_apply` | `plan` со всем ответом preview |
| `metadata.create_preview` для `create-module` | `metadata.object_schema` → `/result/requestSchemas/create-module` | `metadata.create_apply` | `plan` со всем ответом preview |
| `metadata.add_preview` для [обычного реквизита или колонки](metadata-creation.md#строка-или-число-через-tools) | `metadata.create_schema` с `kind: "attribute"` → `/result/requestSchemas/add` | `metadata.add_apply` | `plan` со всем ответом preview |
| `metadata.add_preview` для [реквизита регистра накопления](metadata-creation.md#реквизит-регистра-накопления) | `metadata.create_schema` с `kind: "attribute"` → `/result/requestSchemas/add`, с `allKinds: true` → `/result/requestSchemas/addAttribute` | `metadata.add_apply` | `plan` со всем ответом preview |
| `metadata.add_preview` для [измерения регистра накопления](metadata-creation.md#измерение-регистра-накопления) | `metadata.create_schema` → `/result/requestSchemas/add` | `metadata.add_apply` | `plan` со всем ответом preview |
| `metadata.form_preview` | [Без полной схемы](#как-проверить-обработчик-перед-привязкой-события) через `metadata.object_schema` и состояние формы или через полную `metadata.form_schema` → `/result/requestSchemas/form-edit` | `metadata.form_apply` | `plan` со всем ответом preview |
| `metadata.property_preview` | `metadata.inspect` → `/result/editing/requestSchemas/change` | `metadata.property_apply` | `request` из исходных аргументов preview |
| `metadata.role_rights_preview` | `metadata.role_rights` → `/result/discovery/requestSchemas/preview` | `metadata.role_rights_apply` | Исходный `request` с добавленным `outputSnapshot` |

1. Возьмите источник схемы из `workflow.previewInput.schemaFrom`. Для формы этот
   путь по-прежнему указывает на полную схему. Можно сразу выбрать
   `workflow.previewInput.splitDiscovery` и получить схему запроса и состояние
   раздельно. Тогда `previewInput.snapshots[].from` относится к ответу
   `stateFrom`. Для `metadata.create_preview`
   выберите запись в `workflow.previewInput.schemaFromByOperation` по значению
   `operation`. Она указывает на ту же схему, что и `inputSchemaFromByOperation`
   у preview. Вызовите указанный `tool` и найдите схему по `pointer` в
   **полном ответе**. Для [мастера формы документа](metadata-authoring.md#мастер-формы-документа)
   передайте ID документа в `parent` и `kind: "form"`. Проверьте `operations`,
   схему `create-document-form` и `supported` выбранного варианта. Используйте
   его ключи полей. При `makeDefault: true` скопируйте `defaultForm` в
   `expectedDefault`, включая `null`. Если схема мастера отсутствует,
   остановитесь. Обычная схема `create` подходит только для обычного создания.
   Для [модуля](metadata-authoring.md#добавить-модуль) передайте ID владельца в
   `parent`. В `discoveryFromByOperation.create-module` указан источник ролей
   `result.moduleRoles`. Проверьте роль там, даже если в `operations` нет
   `create-module`. При отсутствии схемы или роли остановитесь.
   Для `metadata.add_preview` у собственного справочника или документа XML 2.20
   и их табличных частей запросите явный `kind: "attribute"`. Проверьте схему
   `add` для этого владельца. Выберите одну строку с `length` и `fixed` либо
   число с `digits`, `fractionDigits` и `nonNegative`. Включайте и значения `false`.
   Для регистра накопления после `allKinds: true` используйте
   `result.kindOptions[].requestSchemaPointer` выбранного доступного вида.
   Сверьте `kind.const`, `owner.const` и `snapshot.const` в
   `properties.request.properties` с видом, владельцем и снимком ответа.
   Для ссылки сравните `types.items.properties.object.enum` с
   `typeSets[typeSet].referenceIds`. У реквизита с `PriorDate` список
   `referenceIds` пуст. Выберите одну ветку `types.items.oneOf` и сверьте
   её константы с `capabilities.primitiveTypes[].default` того же набора.
   Для Булево передайте `"types":[{"kind":"boolean"}]` без других полей элемента.
   Для даты передайте `"types":[{"kind":"date","fractions":"date"}]`.
   Для Числа передайте `"types":[{"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false}]`.
   Если компонент вернул только дату или дату и Булево, Число недоступно.
   Если указателя нет, запросите явный `kind` и проверьте `requestSchemas.add`
   в этом ответе. При отсутствии схемы или несовпадении вида остановитесь.
   Здесь и далее пути вида `/result/…` — JSON Pointer. Проверьте доступность
   операции в этом проекте. Для формы и свойства проверьте `writable`, для
   [поля свойства](metadata-editing.md#как-собрать-запрос-из-discovery) также
   нужен статус `previewRequired`.
2. Соберите значение поля `previewInput.field` по найденной схеме.
   В `previewInput.snapshots[]` путь `from` отсчитывается от полного ответа
   источника, `to` — от значения поля `request`. Для создания список пуст.
   Для формы, измерения и реквизита скопируйте `/result/snapshot` в `/request/snapshot`. Для свойства
   и прав роли нужен `/snapshot`. У свойства условие `requiredWhenField` вычисляется относительно
   выбранного элемента массива по `previewInput.fieldsFrom`
   (`/result/editing/fields`). При `true` сохраните также
   `contextSnapshot` из того же ответа. Отсутствие данных о зависимости
   нельзя трактовать как `false`.
3. Сохраните аргументы preview. Проверьте ответ по `outputSchema`, покажите
   изменения пользователю и получите согласие на конкретную запись.
   Если `changed: false`, запись не требуется. Для `applyInput.source`
   выберите `fullPreviewResponse` (весь ответ, пустой `pointer`) или
   `originalPreviewInput` (аргументы preview, `pointer: "/request"`).
   Перенесите выбранное значение в поле `applyInput.field`. В версии 1
   оставьте его без изменений. В версии 2 выполните перенос по
   `applyInput.copyFromPreviewResponse`, описанный ниже.
4. Проверьте внешний объект по `inputSchema` выбранного apply. У него
   `requiresAllowWrite: true`. Аргумент `applyGuard.flag` (`--allow-write`)
   передаётся в командной строке. CLI проверяет флаг до чтения stdin.
   Согласие получает вызывающая сторона (`approval: "callerRequired"`).
   CLI не проверяет историю вызовов preview или факт согласования.

У `metadata.add_preview` две ветви схемы `prepared`. В обеих обязательны
`request.snapshot`, `identity.uuid` и `expectedOutputSnapshot`. Для измерения
или реквизита регистра накопления также обязательны `projectSnapshot` и
`referenceSnapshots`. У обычного реквизита или колонки с одним примитивом
этих полей нет. Не добавляйте их даже со значениями `null` или `{}`.
При добавлении примитива компонент под блокировкой заново проверяет профиль
и сверяет весь `result` с восстановленным планом, включая путь, диапазон и
текст вставки. Перед записью он блокирует владельца и корень конфигурации
и проверяет, что корень не изменился за время сверки. Эта проверка относится
к текущему применению. План примитива не содержит снимка всего проекта.
При конфликте запросите новый preview.
Для нового маршрута нужны обе обновлённые программы. Старый компонент
отклоняет внутренний конверт с версией маршрута до записи.

Для создания объекта и формы в `plan` входят и `schema_version`, и `result`.
Сохраните `prepared` вместе с `sourceSnapshot`, `expectedOutputSnapshot`,
исходным запросом и выделенными для создания идентификаторами.
Backend заново строит план из `prepared` и проверяет снимки. Отображаемые
замены не служат инструкциями на запись. Для свойства backend заново
проверяет **исходный запрос** со снимками. Поля `changes`, `files` и
возможный `impact` из preview предназначены для просмотра.

## Прямые права одной роли

Инструмент `metadata.role_rights` показывает прямые записи роли для одного
объекта или конфигурации (`scope: "object"` или `"configuration"`). Если ID
известны, достаточно одного чтения. Иначе найдите каждый ID через
`metadata.list` по `kind` и `search`, учитывая `nextAfter`. Проверьте точное
совпадение и однозначность `objects[].id.objectId`. Файловые пути не подходят.

```sh
printf '%s\n' '{"objectId":"catalog:Items","roleId":"role:Operator"}' |
  eska tools call metadata.role_rights
```

### Если содержимое прав недоступно

В основной конфигурации создание роли регистрирует её в `Configuration.xml`
и добавляет дескриптор. Роль уже видна в `metadata.list`, хотя файла
`Roles/<Имя>/Ext/Rights.xml` может ещё не быть. Тогда чтение проверенной
пары возвращает ошибку без снимка и схем для записи.

```json
{"schema_version":1,"error":{"kind":"object_invalid","details":{"field":"rights","reason":"role_rights_source_missing"}}}
```

Для `object_invalid` с `details.field = "rights"` учитывайте `details.reason`.

| Причина в discovery v1 | Что делать |
| --- | --- |
| `role_rights_source_missing` | Нет самого `Ext/Rights.xml`. Проверьте полноту выгрузки. Для новой роли запросите штатную выгрузку содержимого прав из 1С. Не создавайте файл по шаблону расширения. |
| `role_rights_descriptor_version_mismatch` | Версия XML дескриптора роли или выбранного объекта отличается от версии `Configuration.xml`. Сверьте дескрипторы одной выгрузки. |
| `role_rights_source_version_mismatch` | Дескрипторы согласованы, но версия XML в `Rights.xml` отличается от корневой. Проверьте, из какой выгрузки взят файл. |
| `unsupported_role_rights` | Другой неподдержанный случай, например неподдерживаемая версия корня. Старый компонент может вернуть эту общую причину и для трёх случаев выше. |

Дескрипторы проверяются до чтения прав. Отсутствующий или некорректный
атрибут версии сам по себе не доказывает расхождение. Ошибки чтения пути
и разбора XML не означают, что файла нет. При отказе остановитесь
(`automaticRetry: false`). Отсутствие файла не позволяет судить об эффективных
правах или подставлять пустой список. Preview и apply не создают файл.
Если после чтения изменились байты `Rights.xml`, старый снимок может вызвать
`property_conflict` с причиной `role_rights_review_required` ещё до разбора
содержимого. После устранения причины заново прочитайте пару и согласуйте
новый preview.

### Если чтение успешно

1. Проверьте все три инструмента в каталоге, одинаковый `workflow` версии 2
   у preview и apply, затем фактические ID, `result.discovery.version: 1` и
   `directOnly: true`. Версия JSON-конверта остаётся 1. При несовместимом
   компоненте, отказе парсера или отсутствии схем остановитесь. Tools не
   повторяет команду без `--discovery-version 1`. Используйте `eska` и
   `eska-project` из одного комплекта. Если компоненты ожидают разные схемы
   запроса прав, чтение может вернуть `invalid_backend_response`.
2. В `result.rights[]` поле `declared` отличает отсутствие записи от явного
   запрета. `enabled` показывает записанное значение. `editable` относится
   к строке, `writable` к источнику и профилю. Строки с `restricted:true`
   менять нельзя. В ответе нет условий и шаблонов RLS. По этим данным нельзя
   определить эффективные права пользователя.
3. `requires` перечисляет прямые предпосылки. Пустой массив означает, что
   правило не требует других прав, `null` означает неизвестное правило.
   `enabledDependents` перечисляет известные включённые права, которым
   сейчас нужна эта строка. При `discovery.unmodeledEnabled:true` модель
   неполна. Не подбирайте отключения автоматически. Отказ
   `role_right_dependencies_unknown` не указывает конкретного зависимого права.
4. Возьмите **обе** схемы Draft 2020-12 из `result.discovery.requestSchemas`
   по `previewInput.schemaFrom` и `applyInput.schemaFrom`. Они описывают
   внутренний `request`. При `writable:false` или отсутствии редактируемых
   имён получаются схемы `{"not":{}}`. Остановитесь. Иначе сохраните
   `schemaVersion:1`, оба ID и `snapshot` по `const` из чтения. Для `changes`
   задайте от одной до `maxItems` записей с разными именами из `enum` и
   логическим `enabled`. Обе схемы запрещают повтор одного `name` даже
   при разных значениях `enabled`. Лишние поля и повторяющиеся ключи на любой глубине
   отклоняются. Снимок из `metadata.inspect` не подходит.

Например, если включены `Read`, `View`, `Update` и `Edit`, попытка снять только
`Update` оставляет включённый `Edit` без обязательного права. Ответ preview
содержит подробности первого отказа в порядке правил.

```json
{"schema_version":1,"error":{"kind":"object_invalid","details":{"field":"rights","reason":"role_right_dependencies","right":"Edit","missing":["Update"],"blockers":[{"prerequisite":"Update","state":"disabled"}]}}}
```

`right` указывает зависимое право. Для каждого имени в `missing` соответствующий
элемент `blockers` поясняет причину в предложенном итоге. Значение `disabled`
означает выключение, `absent` — отсутствие записи, `restricted` — включённое
основание с ограничением при новой выдаче, `unavailable` — состояние, которое
не удалось определить. При несогласии на снятие `Edit` остановитесь. Изменять
другие права или снимать условия автоматически нельзя.

Если согласована проверка обоих отключений, отправьте в
`eska tools call metadata.role_rights_preview` следующий объект, подставив
снимок чтения вместо строки в угловых скобках.

```json
{"request":{"schemaVersion":1,"objectId":"catalog:Items","roleId":"role:Operator","snapshot":"<result.snapshot>","changes":[{"name":"Update","enabled":false},{"name":"Edit","enabled":false}]}}
```

- В **запросе** preview поле `outputSnapshot` запрещено. Сверьте в ответе
  исходный `snapshot`, путь к единственному `Rights.xml` выбранной роли и
  каждое изменение по имени, `before` и `after`. Значение `before:null`
  означает создание записи. Отключение отсутствующего права ничего не
  добавляет. При неожиданной дельте или `changed:false` не вызывайте apply.
- После согласования дельты скопируйте `/request` исходных аргументов preview.
  Перенесите в копию только `/result/outputSnapshot` из полного ответа preview
  по пути `/outputSnapshot`. Проверьте копию по схеме `apply` и передайте её
  в поле `request` вызова `eska tools call metadata.role_rights_apply --allow-write`.
  Сохраните те же `--project-dir` и `project`. Флаг проверяется до чтения stdin.
- Backend под блокировкой проверит пару, текущие исходники, допустимость всего
  набора, снимок и доказательство результата. Доказательство связано с парой,
  исходным снимком и итоговым XML. Оно не хранит историю согласований или
  порядок строк запроса. Запись без изменений отклоняется с
  `role_rights_no_changes`.
- После успеха один раз перечитайте ту же пару и сверьте значения.
  `outputSnapshot` не служит новым снимком состояния. При конфликте нужна
  новая проверка и новое согласование. При потере ответа, неизвестном
  результате или `writeOutcomeUnknown:true` ограничьтесь чтением. Повторять
  запись автоматически нельзя.

## Как перечитать форму после apply

Сохраните тот же каталог проекта, `project` и `formId`. Для проверки
[узлов и привязок](metadata-authoring.md#проверка-состояния-формы) запросите
проекцию и проверьте метку `result.projection = {"version":1,"sections":["nodes"]}`.

```sh
printf '%s\n' '{"formId":"document:Order/form:Main","sections":["nodes"]}' |
  eska tools call metadata.form_schema
```

Сравните `result.prepared.expectedOutputSnapshot` из preview с `result.snapshot`
после применения и при перечитывании. Проверьте цели из `assignedIds`, типы и
привязки в `nodes`. При расхождении остановитесь и проверьте фактический источник.
`prepared.sourceSnapshot` учитывает входные зависимости плана и хранится
отдельно от исходного `request.snapshot` формы и ожидаемого снимка результата.

Проекция и `writable: true` не разрешают запись. Для следующего изменения
снова проверьте [схему запроса и состояние формы](#как-проверить-обработчик-перед-привязкой-события).
При необходимости уточните [данные конкретного свойства](#как-подготовить-setproperty-без-полной-схемы-формы).

### Как получить тип для реквизита формы

Найдите точный корневой ID справочника или документа в `metadata.list`
(`result.objects[].id.objectId`), затем запросите варианты только этого объекта.

```sh
printf '%s\n' '{"formId":"document:Order/form:Main","typeOwnerId":"catalog:Товары"}' |
  eska tools call metadata.form_schema
```

При необходимости добавьте тот же `project`, что использовали в `metadata.list`.
Не передавайте `sections` вместе с `typeOwnerId`. Проверьте метку
`result.projection = {"version":1,"sections":["typeOptions"],"typeOwnerId":"catalog:Товары"}`.
Используйте `key`, `member` и квалификаторы из `result.typeOptions.choices`
в существующем запросе `addDefinition` или `setProperty` свойства `Type`.
Учитывайте `typeOptions.limits`. Схему `form-edit` получите через
`metadata.object_schema` либо полную схему формы без `sections` и `typeOwnerId`.

Сверьте контекст и свежий снимок формы, затем проверьте preview. Снимок формы
не фиксирует изменения типов и прав проекта. `writable:true` и получение
варианта типа не разрешают запись. Прежние проверки и `--allow-write`
сохраняются. При отказе или ответе старого компонента автоматического
повтора с полной схемой нет. Подробный [контракт проекции типов](metadata-authoring.md#составные-типы-реквизитов-формы).

### Как проверить обработчик перед привязкой события

В `eska tools list` у `metadata.form_preview` и `metadata.form_apply` есть
необязательное поле `workflow.previewInput.splitDiscovery` версии 1.
Оно описывает два чтения для правок формы без полной `metadata.form_schema`.
Вызывающая сторона выполняет каждый шаг через `eska tools call`.
Этот порядок подходит и со старым каталогом без подсказки, если доступны
оба чтения и компонент возвращает все нужные поля. Сохраните одни и те же
`--project-dir`, `project` (если задан) и компонент во всех вызовах.
Ни каталог, ни эти чтения не подтверждают существование процедуры и не дают
разрешения на запись.

1. Вызовите `metadata.object_schema` (`editRequestSchemaFrom`) без `parent`
   и `kind`. Ниже приведён полный вход для одного проекта. В workspace
   добавьте только `project` на верхнем уровне каждого примера.

   ```json
   {}
   ```

   По `/result/requestSchemas/form-edit` возьмите схему **всего** значения
   `metadata.form_preview.request`. От неё отсчитайте `operationsPointer`
   (`/$defs/formOperation/oneOf`). Найдите ровно одну ветку нужной операции.
   Для существующей процедуры примените `existingHandler.select` и
   `existingHandler.require` внутри ветки. У неё `/properties/kind/const`
   должно быть `"setEvent"`, а `/properties/requireExisting/type` должно быть
   `"boolean"`. Если ветки нет, она повторяется, флаг не объявлен или тип
   другой, **остановитесь до preview**. Не запрашивайте состояние формы.
2. Отдельно вызовите `metadata.form_schema` (`stateFrom`) для точного ID формы
   без `typeOwnerId`.

   ```json
   {"formId":"document:Sale/form:Card","sections":["nodes"]}
   ```

   В свежем ответе проверьте `/result/projection` на точное равенство
   `{"version":1,"sections":["nodes"]}`, `/result/form` на совпадение с
   `formId` и путь `/result/path` к XML этой формы. Сверьте контекст проекта
   в `/result/xmlContext` с первым ответом. Для формы нужен `targetKind: "formPayload"`,
   для события корня — ровно одна цель `{"kind":"root"}` в `/result/nodes`.
   Если `/result/writable` не равно `true`, остановитесь. Только из свежего
   ответа формы берите `/result/snapshot`. Проекция не содержит
   схем запросов. Для других операций отдельно проверьте необходимые
   [свойства](#как-подготовить-setproperty-без-полной-схемы-формы) или
   [типы](#как-получить-тип-для-реквизита-формы). Не угадывайте значения.
3. Только после обеих проверок вызовите `metadata.form_preview`. Замените
   `S` снимком формы в `/request/snapshot` относительно значения поля `request`.
   Для [события корня](metadata-authoring.md#привязка-события-к-существующей-процедуре)
   укажите имя процедуры и `requireExisting: true`. Для `OnOpen` нужна клиентская
   процедура с одним параметром, для `OnCreateAtServer` — серверная с двумя.

   ```json
   {"request":{"schemaVersion":1,"request":{"form":"document:Sale/form:Card","snapshot":"S","operations":[{"kind":"setEvent","target":{"kind":"root"},"event":"OnOpen","handler":"OpenCard","requireExisting":true}]}}}
   ```

4. По `existingHandler.previewChecks` проверьте ответ preview. Сверьте
   `/result/prepared/request` с внутренним запросом, включая форму и снимок,
   а в `/result/prepared/request/operations` — событие, имя и `requireExisting: true`. В
   `/result/inputs` нужны пути именно этой формы и её `Ext/Form/Module.bsl`.
   Сохраните `/result/prepared/sourceSnapshot` со всем планом. Он учитывает
   точные байты модуля и XML. При `changed: false` остановитесь. После проверки
   и согласования изменений передайте весь ответ в `plan` для `metadata.form_apply`
   с `--allow-write`. Записывается только XML.

При пропуске данных, расхождении, ошибке или превышении лимита остановитесь.
Даже отдельное чтение может превысить лимит Tools в 8 МиБ на поток компонента.
Не повторяйте вызовы автоматически, в том числе с полной схемой. Никогда не
убирайте `requireExisting` и не заменяйте его на `false` для обхода отказа.
Обычный `setEvent` допускает отсутствующую процедуру, а пропуск `handler`
или `null` снимает привязку. При смене компонента или `property_conflict`
для нового плана заново пройдите оба чтения, preview и согласование.

### Как подготовить setProperty без полной схемы формы

1. Проверьте `discovery.version: 1` у `metadata.form_properties`. По
   `discovery.editRequestSchemaFrom` вызовите `metadata.object_schema` с `{}`
   или только с тем же `project`. По пути `/result/requestSchemas/form-edit`
   возьмите схему **всего** значения `metadata.form_preview.request`. Проверьте
   наличие нужной операции. При смене компонента получите схему заново.
2. Запросите [свойства точной цели](metadata-authoring.md#свойства-одного-узла-или-вида)
   и проверьте `discoveryVersion`, `form`, `path`, `node.target`, `node.kind`,
   родителя, привязку, `xmlContext`, снимок и права. Если использовали `nodes`,
   сверьте их с этим чтением. При расхождении определите цель заново.
   Для следующего изменения перечитайте состояние после apply, даже если ID известен.
3. Для `Visible` или подтверждённого перечисления проверьте точную запись
   `source:"property"`, XML-имя и допустимую форму значения. У существующей
   строки обязательны совпадение namespace и `writable:true`. По одному
   `nodeKind`, при запрете, дубликатах или пустом каталоге остановитесь.
   Для отсутствующей строки допустимость добавления определит preview.
4. Вложите снимок из свежего `metadata.form_properties.result.snapshot`
   во внутренний `request.snapshot`. Сверьте его с `prepared.request.snapshot`,
   сохраните отдельный `prepared.sourceSnapshot`. Для apply по-прежнему нужны
   согласованный preview целиком в `plan` и флаг `--allow-write`. При конфликте
   перечитайте данные и составьте новый план. Автоматически повторять запись нельзя.

## Как определить исход

`outputSchema` и `errorSchema` — самостоятельные JSON Schema Draft 2020-12
для **полного** ответа об успехе и ошибке соответственно. Проверяйте также
код выхода (0 или 1). Схемы описывают структуру ответа. Они не проверяют
актуальность XML, допустимость конкретной правки и равенство снимков.
Сохраняйте все поля полученного плана. Парсер сохранённых планов отвергает
неизвестные ключи конверта и `result`.

При успехе используйте `outcomes.success`. У формы `changed` может быть
`false`. У свойства `applied: true` подтверждает выполнение запроса, даже
если байты остались прежними. Для следующей правки снова вызовите
`metadata.inspect`, поскольку `editing` в ответе apply не содержит discovery.

При ошибке выберите **первое** правило `outcomes.errors[]`, у которого все
указатели в `when` существуют в полном ответе и значения точно совпадают
с учётом типов JSON. Используйте его `writeOutcome` и `nextAction`.
Это рекомендации каталога. Фактические коды и подробности остаются в
`error.kind` и `error.details`. Набор правил открыт.

| Сигнал после apply | Исход и действие |
| --- | --- |
| `error.details.writeOutcomeUnknown: true`, в том числе при потере ответа компонента | `unknown` → `inspectState`. Остановитесь и сверьте исходники с просмотренным изменением. Этот признак имеет приоритет над кодом. |
| `creation_committed_refresh_required` для добавления полей, `object_committed_refresh_required` для создания или прав роли, `form_committed_refresh_required` для формы, `property_committed_refresh_required` для свойства | `committed` → `refreshState`. Запись состоялась, обновление состояния не удалось. Перечитайте проект. Не отправляйте apply снова. |
| `property_conflict` в любом семействе или `property_context_required` у свойства | `rejected` → `refreshAndReview`. Получите актуальные данные и снимки. Новый preview требует нового рассмотрения. |
| `object_input_invalid` или `creation_input_invalid` с `details.field: "plan"` | `rejected` → `discardPlan`. Чужое семейство может дать `invalid_result`, отсутствие снимка в `prepared` — `invalid_prepared_request`. Не исправляйте план вручную. |
| `invalid_request`, в том числе при передаче ответа preview вместо запроса свойства | `rejected` → `checkInput`. Проверьте схему, уровень вложенности и источник запроса. |
| `object_invalid` у прав роли | `rejected` → `stop`. Разберите причину и согласуйте любые дополнительные изменения. |
| `object_invalid` у создания, `form_invalid` или `property_invalid` в соответствующем семействе | `rejected` → `checkInput`. Проверьте данные операции и подробности ошибки. |
| `component_missing`, `component_invalid`, `component_incompatible` при выборе компонента | `rejected` → `checkComponent`. Проверьте установку и совместимость `eska-project`. |
| `property_read_only` | `rejected` → `stop`. Учитывайте ограничения проекта и источника. |
| `write_flag_required` | `rejected` → `obtainApproval`. Запись заблокирована. Не добавляйте флаг автоматически. |
| `property_recovery_required` | `unknown` → `inspectRecovery`. Проверьте [журнал](metadata-authoring.md#удаление-и-восстановление) через `metadata recover` с `action: "inspect"`. В Tools этой команды нет. |

Если подходящего правила нет, ответ потерян, не соответствует схеме или
противоречит коду выхода, используйте `outcomes.fallback`. Для apply это
`unknown` и `inspectState`, для preview — `notWritten` и `stop`.
После неопределённого исхода используйте только чтение, например
`metadata.list`, `metadata.form_schema`, `metadata.inspect`. Пустой журнал
сам по себе не доказывает, что записи не было. Во всех случаях
`automaticRetry: false`. Не повторяйте запись автоматически.

### Как уточнить ошибку свойства

Для `metadata.property_preview` и `metadata.property_apply` применяйте
`outcomes.automaticRetry: false` и прежний порядок правил даже при наличии
[причины отказа](metadata-editing.md#причины-отказа-при-изменении-свойства).
После apply признак `error.details.writeOutcomeUnknown: true` важнее
`kind` и `reason`. В этом случае сначала выясните фактическое состояние.

При `property_invalid` с `unsupported_type_key` или `duplicate_type_key`
сверьте `details.source` с `editing.discovery.sources.types.tool`
и убедитесь, что у нужного поля `discovery.source` равен `types`,
а `changeKind` равен `dataType`. Для чтения `metadata.property_types`
возьмите из `details` ровно три поля и вложите в `request`.

```json
{"request":{"schemaVersion":1,"objectId":"document:Sale/attribute:Target","path":[{"key":{"namespace":"http://v8.1c.ru/8.3/MDClasses","name":"Type"},"occurrence":0},{"key":{"namespace":"http://v8.1c.ru/8.1/data/core","name":"Type"},"occurrence":1}]}}
```

Сохраните исходные каталог и внешний `project`, если он был задан.
`inputPointer` относится к внутреннему запросу, во внешних аргументах
ключ находится по `/request/change/key`. Не выбирайте замену самостоятельно.
При `property_conflict` с `source_snapshot_mismatch` перечитайте
`metadata.inspect` для того же `objectId`. Сверьте цель и получите новый
preview, если изменение ещё требуется. Причина не даёт разрешения на запись.

## Лимиты вызова

`limits.stdinBytes` и общий `result.inputLimitBytes` ограничивают весь вход
Tools 8 МиБ. Компонент получает отдельно сериализованное значение
`limits.backendInputField`. Его предел `backendInputBytes` составляет 1 МиБ
для `request` и плана `metadata.add_apply`, 64 МиБ для остальных планов.
У квалифицированного примитива в 1 МиБ входит и служебное поле
`"qualifiedAttributeVersion":1`, которое Tools добавляет самостоятельно.
Через Tools план вместе с внешними
аргументами всё равно должен поместиться в 8 МиБ. Даже успешно полученный
preview может не поместиться в следующий вызов.

Лимит вывода компонента `backendOutputBytesPerStream` равен 8 МиБ отдельно
для stdout и stderr. На ожидание компонента отведено 120 секунд
(`backendTimeoutSeconds`), на завершение после отмены — ещё 2 секунды
(`backendCancellationGraceSeconds`). Тайм-аут не гарантирует отмену записи.

## Табличные макеты печатных форм

`metadata.spreadsheet_read` получает структурированные данные зарегистрированного
табличного макета. Идентификатор выбирается из `metadata.list`, а не из пути XML.
Например, обзор общего макета:

```json
{"request":{"schemaVersion":1,"objectId":"common-template:Счет","view":"overview"}}
```

Используйте `rowCount`, `columnCount`, `languages`, счётчики и `snapshot`
из ответа. Результат также содержит `requestSchemas.preview/apply` для
подтверждённых операций, если исходник разрешено менять. Поля `writable`
и `formatWritable` не заменяют согласие вызывающего на запись.

Для чтения используйте `view: "cells"`, `"areas"`, `"parameters"`,
`"drawings"`, `"rows"`, `"columns"`, `"merges"`, `"formats"`,
`"fonts"`, `"lines"` или `"pictures"`. Для страниц сохраняйте `snapshot` обзора; следующее
смещение берётся из `nextOffset`, при `null` список закончился.
Размер страницы по умолчанию 64, максимум 100. `query` ищет без учёта
регистра в выбранном представлении; `cells` и `parameters` поддерживают
необязательный включающий `range` с нулевыми координатами. В ячейках
возвращаются существующие разреженные записи, а не пустая плотная
матрица. Номера наборов колонок, форматы с используемыми шрифтами
и линиями, все вхождения параметров и расшифровок (в том числе рисунки)
сохраняют свои координаты, вид и идентичность. Именованные рисунки,
числовое оформление по языкам и отдельные наборы колонок не смешиваются
с областями и обычными ячейками. В рисунках и картинках нет PNG/base64.
Пример:

```json
{"request":{"schemaVersion":1,"objectId":"common-template:Счет","view":"cells","range":{"startRow":0,"endRow":9,"startColumn":0,"endColumn":7},"limit":64,"query":"Товар"}}
```

Изменение обычного текста требует точных `row`, `column` и
`language` из `editableLanguages` выбранной ячейки. Изменение
оформления требует также `formatWritable: true` и
`formatEditable: true`. Передайте `operation: "text"` с `text`
или `operation: "format"` с непустым `patch` (цвета RGB, выравнивание).
Конкретная схема в обзоре зависит от профиля макета. Выполните
`metadata.spreadsheet_preview` с первоначальным запросом, покажите
`before/after` пользователю, затем только после согласия вызовите
`metadata.spreadsheet_apply --allow-write` с тем же запросом и
`outputSnapshot` непосредственно из preview. Сверьте новый снимок
через чтение; при неопределённом результате записи никогда не
повторяйте Apply автоматически. Без изменений не создаётся новая запись.

Это первые семантические операции, а не универсальная XML-запись.
Создание пустого листа, новых ячеек и записей оформления описано ниже.
Геометрия, области и объединения описаны ниже. Для рисунков
нужен отдельный подтверждённый контракт.


### Поиск и замена обычного текста

Для подходящего собственного макета обзор возвращает ветку `replaceText`
в `requestSchemas`. Операция ищет буквальный текст в существующих ячейках
выбранного языка, по всему макету или в указанном диапазоне. Координаты
с нуля, обе границы диапазона включены.

```json
{
  "request": {
    "schemaVersion": 1, "objectId": "common-template:F_Order",
    "snapshot": "<снимок из metadata.spreadsheet_read>",
    "operation": "replaceText",
    "replace": {
      "query": "Товар", "replacement": "Материал", "language": "ru",
      "caseSensitive": false, "wholeCell": false,
      "range": {"row": 0, "column": 0, "endRow": 40, "endColumn": 20}
    }
  }
}
```

Без `range` проверяется весь макет. Пустое `replacement` удаляет текст
совпадения. Поиск без учёта регистра использует Unicode lowercase с границами
исходных символов; регулярные выражения и нормализация не выполняются.
Не переименовываются параметры, выражения шаблонов, рисунки и другие языки.
Защищённые совпадения учитываются в `skippedCells` и `skippedOccurrences`,
слишком длинные тексты — в `unexaminedCells`. Ячейки внутри объединений с
отдельным набором колонок консервативно пропускаются.

`metadata.spreadsheet_preview` возвращает `cells` с координатами,
`before`, `after` и количеством совпадений. Проверьте также счётчики
пропущенных ячеек. После явного согласия передайте первоначальный запрос
и `outputSnapshot` в `metadata.spreadsheet_apply --allow-write`.
Замена атомарна, до 512 изменённых ячеек и 256 КиБ текста предпросмотра:
при превышении границ ничего не записывается, сузьте диапазон.
Незатронутые символы, исходное написание XML-сущностей и переносы строк
сохраняются. Поддерживается подтверждённый собственный профиль XML 2.20;
внешние макеты и автоматическое переименование параметров не поддерживаются.


### Кисть оформления

В собственном макете XML 2.20 `paintFormat` копирует явное оформление ячейки (шрифт, цвета, выравнивание, границы и поддерживаемые свойства размещения) на существующие ячейки основного набора колонок. Текст, параметры, подстановки, размеры ячеек и числовые форматы не изменяются. Не копируется унаследованное оформление.

```json
{
  "request": {
    "schemaVersion": 1, "objectId": "common-template:F_Order",
    "snapshot": "<снимок из metadata.spreadsheet_read>",
    "operation": "paintFormat",
    "paint": {"sourceRow": 11, "sourceColumn": 1,
      "range": {"row": 5, "column": 1, "endRow": 8, "endColumn": 1}}
  }
}
```

Координаты с нуля, границы включены; максимум 512 ячеек диапазона. `cells` содержит координаты и `beforeFormat` / `afterFormat`; `sourceFormat` — исходный индекс. Проверьте `skippedCells`, `missingCells`, `unchangedCells` и `addedFormats`. Неподдерживаемые ячейки и отсутствующие записи пропускаются; существующие форматы не перезаписываются. После явного согласия передайте исходный запрос с `outputSnapshot` в `metadata.spreadsheet_apply --allow-write`. Применение атомарно, с проверкой снимка.

### Переименование имени только в макете

До переименования проверьте BSL через `metadata.spreadsheet_read`, `view: "references"`, `query: "area:Имя"` либо `"parameter:Имя"` / `"detail:Имя"`. Явные вызовы и кандидаты показываются отдельно; динамические ссылки могут остаться неизвестными. Поиск не выполняется при открытии макета или повторно при записи. Результаты поиска — состояние на момент проверки, а не доказательство отсутствия динамических ссылок.

В собственных поддерживаемых макетах XML 2.20 операция `renameLayout` переименовывает область, параметр (в том числе точные подстановки `[Имя]` и параметры текстовых рисунков) либо расшифровку в ячейке; одноимённые области и параметры относятся к разным пространствам имён. Несовместимые или неоднозначные вхождения и коллизии отклоняются, код BSL не переписывается. Обязательное `acknowledgeCodeUnchanged: true` означает осознанное переименование только XML макета.

```json
{"request":{"schemaVersion":1,"objectId":"common-template:F_Order","snapshot":"<снимок>","operation":"renameLayout","rename":{"kind":"parameter","from":"Номер","to":"НомерЗаказа","acknowledgeCodeUnchanged":true}}}
```

Preview возвращает `occurrences` (area, cell, template, drawing), `total` и `codeUnchanged`. После согласия примените тот же запрос с `outputSnapshot` и `--allow-write`. Внешние правки исходника не перезаписываются. До 512 изменённых вхождений, неавтоматический перенос кода.

### Создание пустого табличного макета

`metadata.spreadsheet_create_preview` принимает структурированное описание
пустого макета, без XML или файла. Для общего макета `parent` отсутствует
или равен `null`. Для собственного макета документа, отчёта или обработки
используйте точный идентификатор владельца из `metadata.list`. Поддерживается
подтверждённый профиль конфигурации и владельца XML 2.20, язык `ru`,
от 0 до 100 000 строк, от 1 до 4096 колонок.

```json
{
  "request": {
    "schemaVersion": 1,
    "spec": {
      "name": "ПечатнаяФорма", "parent": null,
      "rows": 74, "columns": 33, "language": "ru"
    }
  }
}
```

После проверки плана передайте исходное описание и полный
`result.prepared` в `request.prepared` инструмента
`metadata.spreadsheet_create_apply` с флагом `--allow-write`.
План связан с точной версией XML, владельцем, именем и ожидаемыми байтами.
Повторная запись по устаревшему плану отклоняется. После успешной записи
используйте новый `result.objectId` в `metadata.spreadsheet_read`.
Создание пустого листа не означает поддержку всех структурных правок.


### Пакетное заполнение новых ячеек

Для подходящих макетов обзор возвращает `insertWritable: true` и
ветку `insertCells` в схемах существующих инструментов
`metadata.spreadsheet_preview` и `metadata.spreadsheet_apply`.
Операция создаёт только отсутствующие ячейки: до 512 разных координат
в пределах объявленных размеров, без перезаписи существующих ячеек
или частей объединений. Координаты с нуля. Подтверждённый профиль:
собственная конфигурация XML 2.20 и язык макета `ru`.

```json
{
  "request": {
    "schemaVersion": 1,
    "objectId": "common-template:ПечатнаяФорма",
    "snapshot": "<снимок из spreadsheet_read>",
    "operation": "insertCells",
    "cells": [
      {"row": 0, "column": 0, "content": {"kind": "text", "text": "Заголовок"}},
      {"row": 0, "column": 2, "content": {"kind": "parameter", "name": "Товар", "detailParameter": "Номенклатура"}},
      {"row": 0, "column": 4, "content": {"kind": "template", "text": "Счет [Номер]"}},
      {"row": 2, "column": 6, "content": {"kind": "styleOnly"}, "patch": {"backColor": "#DCEBFA"}}
    ]
  }
}
```

Вместо точечного `patch` можно явно указать 1-based `formatIndex`
из страницы `formats`; тип заполнения должен быть совместим. Номер 0 допустим только с
`styleOnly` и обозначает явную пустую неоформленную ячейку. Для
`styleOnly` требуется формат или patch. Preview возвращает точные
координаты и число добавляемых ячеек, результат-снимок и `outputSnapshot`.
Apply передаёт неизменённый запрос + `outputSnapshot` с `--allow-write`;
конфликт любого адреса отклоняет весь пакет. Сырой XML не нужен.

### Создание и повторное использование оформления

Если обзор возвращает `styleWritable: true`, используйте
`operation: "defineStyles"` в тех же инструментах preview/apply.
Каталог перечисляет виды операций, а полная вложенная схема
доступна в `requestSchemas` выбранного макета. В одном запросе можно
определить до 64 шрифтов, 64 линий и 128 форматов. Каждая запись
имеет локальный ключ (1–64 латинских букв, цифр, дефисов и подчёркиваний).
Ссылка на старый шрифт или линию задаётся как `{"existing": 0}`,
ссылка на запись из того же запроса как `{"key": "regular"}`.
Данные старых форматов не переписываются и их индексы не меняются.

```json
{
  "request": {
    "schemaVersion": 1,
    "objectId": "common-template:ПечатнаяФорма",
    "snapshot": "<снимок из spreadsheet_read>",
    "operation": "defineStyles",
    "styles": {
      "fonts": [{"key":"regular","spec":{"name":"Arial","height":12.3,"decorations":["bold"],"kind":"Absolute","scale":100}}],
      "lines": [{"key":"edge","spec":{"kind":"cell","width":2,"gap":false,"style":"Solid"}}],
      "formats": [{"key":"sum","spec":{"font":{"key":"regular"},"bottomBorder":{"key":"edge"},"fillType":"Parameter","horizontalAlignment":"Right","numberFormat":{"ru":"ЧЦ=15; ЧДЦ=2"}}}]
    }
  }
}
```

Preview возвращает `fontIds`, `lineIds`, `formatIds`, добавленные
счётчики и оба снимка. Шрифты и линии имеют нулевой индекс, форматы
начинаются с 1. Совпадающие записи повторно используются; если все
записи уже есть, `changed=false`, исходник не изменяется. Для применения
передайте неизменённый запрос и `outputSnapshot` с явным `--allow-write`.
Затем используйте возвращённые номера форматов в `insertCells`.

Поддерживаются шрифты Absolute, стандартные украшения, линии ячейки и
рисунка (разные типы), RGB, размеры, выравнивание, перенос, тип заполнения,
границы и подтверждённые поля формата. У числового оформления различаются
отсутствующее свойство, явный пустой объект `{}` и строка языка `ru`;
значимые пробелы сохраняются. Не передавайте XML или поля, отсутствующие
в схеме. Профиль записи пока только Designer XML 2.20, язык ru.

### Геометрия: размеры и независимые наборы колонок

Если обзор возвращает `geometryWritable: true`, операция
`configureGeometry` в `metadata.spreadsheet_preview/apply` принимает
точечно заданные номера форматов из страницы `formats`.
Поддерживаются собственные макеты XML 2.20, язык ru.
Координаты с нуля, формат с 1 (0 допустим для разреженной записи
без явного формата). Номера новых наборов возвращаются из Preview
в `columnSetIds` по локальным ключам. Новая привязка строки
указывается через `{"key":"detail"}`, текущий набор через
`{"existing":"<UUID из columns>"}`, основной набор через `"main"`.

```json
{
  "request": {
    "schemaVersion": 1,
    "objectId": "common-template:ПечатнаяФорма",
    "snapshot": "<снимок из spreadsheet_read>",
    "operation": "configureGeometry",
    "geometry": {
      "columnSets": [
        {"target":"main","columns":[{"index":0,"formatIndex":1}]},
        {"target":{"create":"detail"},"size":7,"columns":[{"index":0,"formatIndex":2}]}
      ],
      "rows": [
        {"row":5,"scope":{"key":"detail"},"formatIndex":3},
        {"row":6,"scope":{"key":"detail"}},
        {"row":8}
      ]
    }
  }
}
```

Номер формата должен существовать и не вводить заполнение
Parameter/Template на геометрическом уровне. До 32 наборов,
4096 записей колонок и 512 строк за один запрос. Индекс колонки -1
задаёт нативный формат по умолчанию набора; сохранённые записи
колонок могут находиться за объявленным размером набора, но
существующие ячейки не должны выходить за него. Параметр
`defaultFormat` меняет общий формат документа. Явная строка без
формата и набора создаёт штатный маркер пустой строки; 1С может
нормализовать такие маркеры при выгрузке.

Preview возвращает `columnSetIds`, `changedRows`,
`changedColumnRecords`, `defaultChanged` и снимки.
Перепривязка строк или изменение числа колонок при наличии
структурных объектов пока консервативно закрыты. Применяйте
только проверенный исходный запрос и `outputSnapshot`, с
`--allow-write`. При отсутствии изменений не записывайте файл.

### Именованные области и объединение без потери данных

Для макетов с `regionsWritable: true` операция `editRegions`
поддерживает добавление/удаление именованной области и
объединение/разъединение прямоугольника. Координаты с нуля,
границы включительно. Для областей Rows колонки равны -1,
Columns строки равны -1, Rectangle имеет обе пары координат.
Необязательный `columnsId` берётся из `spreadsheet_read`
для привязанной области. Операция объединения не стирает
существующие пустые оформленные записи; если покрытая ячейка
содержит текст, параметр, значение или неизвестное содержимое,
весь план отклоняется.

```json
{
  "request": {
    "schemaVersion": 1,
    "objectId": "common-template:ПечатнаяФорма",
    "snapshot": "<снимок из spreadsheet_read>",
    "operation": "editRegions",
    "regions": {
      "areas": [{"name":"Шапка","kind":"Rows","beginRow":0,"endRow":1,"beginColumn":-1,"endColumn":-1}],
      "merges": [{"row":0,"column":0,"endRow":0,"endColumn":2}],
      "removeAreas": [],
      "unmerge": []
    }
  }
}
```

Суммарно до 512 записей за план. `removeAreas` содержит точные
имена существующих областей (обычные ячейки не удаляются),
`unmerge` — точные координаты существующих объединений.
Новые имена не могут конфликтовать с существующими именами областей
и рисунков. Допуск scoped области включает нейтральные пустые
строки, как в нативном образце, но не чужие содержательные наборы.
Пересекающиеся объединения и неизвестные scoped merge отклоняются.
Переименование с анализом/изменением BSL и создание рисунков пока
не являются частью этой операции. Preview возвращает `addedAreas`,
`removedAreas`, `merged`, `unmerged` и снимки; после проверки
передайте тот же запрос с `outputSnapshot` и `--allow-write`.


### Создание рисунков и ресурсов изображений

Для макетов с `drawingsWritable: true` операция `defineDrawings`
принимает отдельные массивы `pictures` и `drawings`. Индексы ресурсов
и форматов от 1, строки/колонки от 0, смещения — единицы нативной 1С.
Поддерживаются пустые картинки и встроенные проверенные PNG
(512 КиБ суммарных декодированных данных), а также параметрический
текст с форматом `fillType: "Parameter"`. `autoSize` обязательно false.
При необходимости используйте `zOrder` для явного порядка; 1С при
выгрузке может сжать пропуски без изменения порядка наложения.
Новые ресурсы адресуются ключом в том же плане, существующие —
`{"existing": 1}`. Пустой или одинаковый PNG переиспользуется.

```json
{
  "request": {
    "schemaVersion": 1,
    "objectId": "common-template:ПечатнаяФорма",
    "snapshot": "<снимок из spreadsheet_read>",
    "operation": "defineDrawings",
    "drawings": {
      "pictures": [{"key":"stamp","spec":{"kind":"empty"}}],
      "drawings": [{
        "key":"stampDrawing","kind":"Picture","formatIndex":1,
        "beginRow":1,"beginRowOffset":0,"endRow":4,"endRowOffset":0,
        "beginColumn":1,"beginColumnOffset":0,"endColumn":4,"endColumnOffset":0,
        "autoSize":false,"pictureSize":"Proportionally",
        "picture":{"key":"stamp"},"names":["ПечатьОрганизации"]
      }]
    }
  }
}
```

Для PNG замените spec на `{"kind":"png","base64":"<содержимое>"}`.
Для текста используйте kind Text, параметр `parameter` и
`pictureSize: "Stretch"`, без поля picture, с существующим
параметрическим форматом. До 32 описаний ресурсных картинок и
128 рисунков в плане; новые имена не конфликтуют с существующими
именами областей и рисунков. Preview возвращает `pictureIds`,
`drawingIds`, `addedPictures`, `addedDrawings`, `addedNames` и снимки.
После проверки передайте тот же запрос с `outputSnapshot` и
`--allow-write`. Существующие рисунки не перезаписываются;
изменение или удаление существующего рисунка, другие типы
и внешние ссылки на изображения за пределами этого контракта.

### Ссылки на макет в BSL

Выборка `metadata.spreadsheet_read` с `view: "references"` доступна
без разрешения записи. `query` — точное существующее имя с префиксом
`area:`, `parameter:`, `detail:` или `drawing:`. Снимок относится к
выбранному макету; каждая ссылка имеет собственный `sourceSnapshot`
и относительный путь BSL, строки и колонки UTF-16 с нуля.
Точная схема элемента результата доступна в `overview.referenceItemSchema`;
она не дублируется в общем каталоге Tools.

```json
{"request":{"schemaVersion":1,"objectId":"common-template:ПечатнаяФорма","view":"references","query":"area:Шапка","limit":64}}
```

`confidence: "explicitTemplate"` означает точную лексическую цепочку
с литеральным именем общего макета, не доказательство динамического
вызова. `candidate` означает обращение с нерешённым получателем в
модуле, где упомянут выбранный макет. Прямые обращения к другому
именованному общему макету исключаются. `scanScope:
"modulesMentioningTemplate"` отличает этот поиск от поиска произвольных
совпадений по всей базе. Комментарии и посторонние строковые литералы
не выдаются за вызовы. `scanComplete: false` означает ограничение
или недоступные модули; `dynamicReferencesUnknown: true` всегда
предупреждает о динамических именах и межмодульных передачах.
`offset`/`nextOffset` продолжают поиск со свежим чтением источников.
Перед переходом проверяйте снимок конкретного модуля. Автоматическая
замена BSL и переименование имён этим запросом не выполняются.


### Диагностика структуры макета

```json
{"request":{"schemaVersion":1,"objectId":"common-template:ПечатнаяФорма","view":"diagnostics","limit":64}}
```

Вызов `metadata.spreadsheet_read` возвращает количество ошибок и
предупреждений, `items` с кодом, важностью, структурным описанием и
`location` (строка/колонка с нуля, набор колонок), если однозначное
место существует. Схема элемента доступна в
`overview.diagnosticItemSchema`. Переход выполняется на текущем
снимке макета; дальнейшие страницы читаются с `snapshot` и `offset`.
`complete: false` сообщает о неполной проекции или достигнутом
пределе проверок. `projectionOnly: true` означает локальную
структурную проверку, не выполнение печати или полную валидацию
схемы 1С. Операция не записывает исходники. Повтор параметра
или стиль под объединением сами по себе не ошибка. Текстовые
квадратные скобки в обычных ячейках, в том числе выражения БСП,
не интерпретируются и не переименовываются этой операцией.

### Сравнение табличных макетов

`metadata.spreadsheet_compare` — операция только для чтения двух объявленных
макетов в одном проекте. Начните с `view: "overview"`, затем запрашивайте
страницы `cells`, `rows`, `columnSets` или `drawings`, передавая оба возвращённых снимка
`beforeSnapshot` и `afterSnapshot`. Изменение любого исходника инвалидирует
продолжение. Адреса ячеек и строк отсчитываются от нуля.

Номера форматов, шрифтов и линий сравниваются по содержимому каталогов, а не
по локальным индексам. Отдельно отмечаются изменения собственных форматов
ячеек, геометрии, областей и объединений. Для рисунков сравниваются имена,
содержимое, положение, оформление, порядок и поддерживаемые статические
PNG (по точным декодированным байтам, а не номеру ресурса). Сгенерированные
ID не считаются отличием сами по себе. Результат `projectionOnly` не
означает равенство XML или печати: в `uncompared` перечислены непрочитанные
рисунки/ресурсы (например, ссылки), эффективное унаследованное оформление
отдельных ячеек и остальные непроецируемые свойства. Используйте `metadata.spreadsheet_read` с
соответствующим ID и снимком для изучения изменённых ячеек.

### Копирование диапазона печатного макета

`metadata.spreadsheet_preview` / `metadata.spreadsheet_apply` с операцией `copyRange` дублируют явные ячейки, включая параметры, расшифровки, шаблоны подстановки, переводные строки, оформление и целиком входящие объединения. Источник и назначение внутри одного макета, в основном наборе колонок, до 512 позиций. Назначение должно быть полностью пустым и не пересекаться с источником, существующими ячейками или объединениями. Именованные области, рисунки, размеры строк/колонок и код BSL не копируются. Неизвестные форматы, частичные объединения и неоднозначные наследуемые оформления отклоняются целиком.

Пример запроса к preview (координаты с нуля):

```json
{"schemaVersion":1,"objectId":"common-template:Sheet","snapshot":"<snapshot>","operation":"copyRange","copy":{"source":{"row":0,"column":0,"endRow":2,"endColumn":4},"destination":{"row":10,"column":0}}}
```

Ответ содержит `cells` (исходный и целевой адрес каждой записи) и `merges` (новые области объединения). После проверки передайте тот же запрос и `outputSnapshot` в apply с `--allow-write`.

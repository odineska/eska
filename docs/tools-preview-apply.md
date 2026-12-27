# Как применять изменения через ESKA Tools

Вызовите [`eska tools list`](metadata-authoring.md#интерфейс-для-ии-агентов-eska-tools).
В `result.tools[]` у каждого из восьми инструментов ниже есть `workflow`,
`outputSchema`, `errorSchema`, `limits` и `outcomes`. Это дополнительные поля
каталога. Формат вызова, `inputSchema`, `inputSchemaFrom`, версия конверта
`schema_version: 1` и ответы `tools call` сохранены.

## Как собрать запрос

Один и тот же `workflow.version: 1` связывает `previewTool` и `applyTool`.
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
| `metadata.add_preview` для [измерения регистра накопления](metadata-creation.md#измерение-регистра-накопления) | `metadata.create_schema` → `/result/requestSchemas/add` | `metadata.add_apply` | `plan` со всем ответом preview |
| `metadata.form_preview` | `metadata.form_schema` → `/result/requestSchemas/form-edit` | `metadata.form_apply` | `plan` со всем ответом preview |
| `metadata.property_preview` | `metadata.inspect` → `/result/editing/requestSchemas/change` | `metadata.property_apply` | `request` из исходных аргументов preview |

1. Возьмите источник схемы из `workflow.previewInput.schemaFrom`. Для `metadata.create_preview`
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
   Здесь и далее пути вида `/result/…` — JSON Pointer. Проверьте доступность
   операции в этом проекте. Для формы и свойства проверьте `writable`, для
   [поля свойства](metadata-editing.md#как-собрать-запрос-из-discovery) также
   нужен статус `previewRequired`.
2. Соберите значение поля `previewInput.field` по найденной схеме.
   В `previewInput.snapshots[]` путь `from` отсчитывается от полного ответа
   источника, `to` — от значения поля `request`. Для создания список пуст.
   Для формы и измерения скопируйте `/result/snapshot` в `/request/snapshot`. Для свойства
   нужен `/snapshot`. Условие `requiredWhenField` вычисляется относительно
   выбранного элемента массива по `previewInput.fieldsFrom`
   (`/result/editing/fields`). При `true` сохраните также
   `contextSnapshot` из того же ответа. Отсутствие данных о зависимости
   нельзя трактовать как `false`.
3. Сохраните аргументы preview. Проверьте ответ по `outputSchema`, покажите
   изменения пользователю и получите согласие на конкретную запись.
   Если `changed: false`, запись не требуется. Для `applyInput.source`
   выберите `fullPreviewResponse` (весь ответ, пустой `pointer`) или
   `originalPreviewInput` (аргументы preview, `pointer: "/request"`).
   Перенесите выбранное значение без изменений в поле `applyInput.field`.
4. Проверьте внешний объект по `inputSchema` выбранного apply. У него
   `requiresAllowWrite: true`. Аргумент `applyGuard.flag` (`--allow-write`)
   передаётся в командной строке. CLI проверяет флаг до чтения stdin.
   Согласие получает вызывающая сторона (`approval: "callerRequired"`).
   CLI не проверяет историю вызовов preview или факт согласования.

Для измерения передайте весь ответ, включая `prepared.projectSnapshot`,
`prepared.request.snapshot`, `prepared.referenceSnapshots`, UUID и
`expectedOutputSnapshot`. Изменённый текст вставки также отклоняется.

Для создания объекта и формы в `plan` входят и `schema_version`, и `result`.
Сохраните `prepared` вместе с `sourceSnapshot`, `expectedOutputSnapshot`,
исходным запросом и выделенными для создания идентификаторами.
Backend заново строит план из `prepared` и проверяет снимки. Отображаемые
замены не служат инструкциями на запись. Для свойства backend заново
проверяет **исходный запрос** со снимками. Поля `changes`, `files` и
возможный `impact` из preview предназначены для просмотра.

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
получите свежую полную схему без `sections` либо используйте следующий путь для
`setProperty` с известной целью и достаточным описанием значения.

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
| `creation_committed_refresh_required` для измерения, `object_committed_refresh_required` для создания, `form_committed_refresh_required` для формы, `property_committed_refresh_required` для свойства | `committed` → `refreshState`. Запись состоялась, обновление состояния не удалось. Перечитайте проект. Не отправляйте apply снова. |
| `property_conflict` в любом семействе или `property_context_required` у свойства | `rejected` → `refreshAndReview`. Получите актуальные данные и снимки. Новый preview требует нового рассмотрения. |
| `object_input_invalid` или `creation_input_invalid` с `details.field: "plan"` | `rejected` → `discardPlan`. Чужое семейство может дать `invalid_result`, отсутствие снимка в `prepared` — `invalid_prepared_request`. Не исправляйте план вручную. |
| `invalid_request`, в том числе при передаче ответа preview вместо запроса свойства | `rejected` → `checkInput`. Проверьте схему, уровень вложенности и источник запроса. |
| `object_invalid`, `form_invalid` или `property_invalid` в соответствующем семействе | `rejected` → `checkInput`. Проверьте данные операции и подробности ошибки. |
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
для `request` и плана `metadata.add_apply`, 64 МиБ для остальных планов. Через Tools план вместе с внешними
аргументами всё равно должен поместиться в 8 МиБ. Даже успешно полученный
preview может не поместиться в следующий вызов.

Лимит вывода компонента `backendOutputBytesPerStream` равен 8 МиБ отдельно
для stdout и stderr. На ожидание компонента отведено 120 секунд
(`backendTimeoutSeconds`), на завершение после отмены — ещё 2 секунды
(`backendCancellationGraceSeconds`). Тайм-аут не гарантирует отмену записи.

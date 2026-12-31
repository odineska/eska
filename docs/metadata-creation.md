# Создание реквизитов и табличных частей

`eska metadata add` создаёт элементы Designer XML через общее Rust-ядро.
Интерактивный мастер, команды для скриптов и IDE используют одинаковые
типы, ограничения, план изменений и проверку перед записью. Платформа 1С
для самой правки исходников не требуется.

Поддержаны реквизиты и табличные части справочников, документов, обработок
и отчётов основной конфигурации, внешних обработок EPF и отчётов ERF.
В существующие табличные части можно добавлять реквизиты. Создание в
расширениях пока не поддержано. Для конфигураций, целых объектов, копирования,
удаления и редактирования форм см. [общее руководство CLI](metadata-authoring.md).

## Интерактивная работа

В каталоге проекта выполните:

```bash
eska metadata add --interactive
```

Мастер предлагает вид элемента, владельца, имя, тип и его параметры,
синоним и комментарий. Уже переданные параметры сохраняются:

```bash
eska metadata add attribute --owner 'document:ВыдачаЗайма' --interactive
```

Перед записью показываются создаваемый элемент, его свойства и изменяемый
файл. Подтверждение принимает `y/n` и `д/н`; отмена не изменяет исходники.
Мастер также показывает эквивалентную команду с явными параметрами.
Подписи свойств и типов берутся из существующих словарей платформы; язык
CLI не меняет имена объектов, коды языков конфигурации или значения JSON.

Для проекта внутри workspace укажите `--project NAME` (`-p NAME`).
Самостоятельный компонент предоставляет те же команды:

```bash
eska-project --project-dir ./demo metadata add --interactive
```

## Явные команды

Добавить строковый реквизит:

```bash
eska metadata add attribute \
  --owner 'document:ВыдачаЗайма' \
  --name КомментарийМенеджера \
  --type string --length 200 \
  --synonym 'ru=Комментарий менеджера' \
  --no-input --format json
```

Добавить табличную часть и числовой реквизит в неё:

```bash
eska metadata add table-part \
  --owner 'document:ВыдачаЗайма' --name Расшифровка \
  --no-input --format json

eska metadata add attribute \
  --owner 'document:ВыдачаЗайма/tabular-section:Расшифровка' \
  --name Сумма --type number --digits 15 --fraction-digits 2 \
  --no-input --format json
```

Ссылочный тип выбирает существующий объект по его логическому идентификатору:

```bash
eska metadata add attribute \
  --owner 'document:ВыдачаЗайма' --name Ответственный \
  --type reference --reference 'catalog:Сотрудники' \
  --no-input --format json
```

Для обычного реквизита документа или справочника с одной прямой ссылкой
`CatalogRef`, `DocumentRef` или `EnumRef` команда `add` записывает после
`FillChecking=DontCheck` свойство `Indexing=DontIndex`. Корень основной
конфигурации, доступный для изменения владелец и цель ссылки должны быть
собственными объектами Designer XML 2.20. Индексирование остаётся выключенным.
Сразу после создания можно [отдельно изменить свойство](metadata-editing.md#индексирование-нового-ссылочного-реквизита).
Для колонок, составных и определяемых типов этот узел не добавляется.

Для [большого составного документного измерения XML 2.20](metadata-coverage.md#большие-однородные-документные-измерения-xml-220)
разрешено до 143 различных прямых собственных DocumentRef. Выбирайте
границу из sameFamilyReferenceCombinations действующего снимка
и передавайте массив ссылок в JSON-плане. Каждая цель проверяется
при предпросмотре и применении; другие группы сохраняют свои пределы.

В [больших однородных измерениях справочников XML 2.20](metadata-coverage.md#большие-однородные-измерения-справочников-xml-220)
тот же проверенный независимый непериодический профиль допускает до
шести различных прямых CatalogRef. Используйте предел Catalog из
схемы и массив ссылок, все снимки целей проверяются при записи.

В [прямых измерениях дневного регистратора XML 2.20](metadata-coverage.md#прямые-ссылочные-измерения-дневного-регистратора-xml-220)
доступны одиночные DocumentRef и EnumRef, группы 2–3 различных
CatalogRef или DocumentRef при трёх выключенных флагах.
Для составного выбора используйте sameFamilyReferenceCombinations
из текущей схемы и снимки всех ссылочных целей.

В [переменных строковых измерениях регистров с регистратором XML 2.20](metadata-coverage.md#переменные-строковые-измерения-регистров-с-регистратором-xml-220)
с тремя выключенными флагами диапазон длины 1–50 для Nonperiodical
и 1–100 для RecorderPosition. CLI: --type string --length N,
без --fixed-length. Доступность определяется актуальной схемой.

В [числовых измерениях регистров с регистратором XML 2.20](metadata-coverage.md#числовые-измерения-регистров-с-регистратором-xml-220)
для Nonperiodical, RecorderPosition и Second с выключенными флагами
выбирайте один точный кортеж разрядности, масштаба и знака из
numberQualifiers текущей схемы. CLI использует --type number
--digits N --fraction-digits M и --nonnegative для
неотрицательной формы. Произвольное сочетание отклоняется.

В [скалярных измерениях периодических независимых регистров XML 2.20](metadata-coverage.md#скалярные-измерения-периодических-независимых-регистров-xml-220)
при выключенных итогах срезов доступны одиночные Date/DateTime и UUID
для Second без основного отбора, DateTime и UUID для Second с отбором,
Булево для Day с отбором и Quarter без отбора. Выбирайте квалификатор
даты по схеме; UUID передаётся как одиночный `{"kind":"uuid"}`.

В [скалярных измерениях регистров с регистратором XML 2.20](metadata-coverage.md#скалярные-измерения-регистров-с-регистратором-xml-220)
при трёх выключенных флагах доступна Дата (Date) для
Nonperiodical, RecorderPosition, Day, Month; Дата и время
(DateTime) для Second; Булево в Nonperiodical, RecorderPosition,
Month, Second. CLI использует --type date --fractions date
или --fractions dateTime, --type boolean; точную доступность
проверяйте по текущей схеме владельца.

В [ресурсах даты независимых периодических регистров XML 2.20](metadata-coverage.md#ресурсы-даты-независимых-периодических-регистров-xml-220)
при выключенных итогах срезов доступны Date для обоих режимов Day,
Month и Second, а также Year с отбором; DateTime для Day с отбором
и обоих режимов Second. Состав даты выбирается из текущей схемы.

В [ресурсах области значений ПВХ XML 2.20](metadata-coverage.md#область-значений-пвх-в-ресурсах-независимых-периодических-регистров-xml-220)
используйте новый явный вид `characteristic-value`, например
`--type characteristic-value --reference chart-of-characteristic-types:ИмяПВХ`.
В JSON — единственный `{"kind":"characteristicValue","object":"chart-of-characteristic-types:ИмяПВХ"}`.
Это значение характеристики, а не ссылка на элемент ПВХ. Обычный
`reference` не подменяет тип; схема предлагает только проверенные
профили и области. Снимок ПВХ и каждого члена проверяется при записи.

В [ресурсах области значений ПВХ с регистратором XML 2.20](metadata-coverage.md#область-значений-пвх-в-ресурсах-регистров-с-регистратором-xml-220)
тот же явный тип characteristic-value допускается только для
подтверждённых RecorderPosition и Nonperiodical с выключенными
тремя флагами. Ссылка на сам ПВХ остаётся независимым выбором реквизита.

В [независимых непериодических полях XML 2.20](metadata-coverage.md#области-значений-пвх-в-независимых-непериодических-полях-xml-220)
`characteristic-value` поддерживает ресурсы из областей 113, 114 или
74 членов и измерения только из областей 113 или 74 членов в точных
собственных профилях без связи типов. Это область значения, а не
ссылка на ПВХ.

В [измерениях с регистратором XML 2.20](metadata-coverage.md#области-значений-пвх-в-измерениях-регистров-с-регистратором-xml-220)
`characteristic-value` также доступен для проверенных Nonperiodical,
RecorderPosition и Month с соответствующим составом области.

В [прямых ссылочных ресурсах независимых периодических регистров XML 2.20](metadata-coverage.md#прямые-ссылочные-ресурсы-независимых-периодических-регистров-xml-220)
с выключенными итогами срезов Day допускает DocumentRef 1–5
при выключенном отборе и одиночный при включённом, Second — 1–3
при обоих состояниях отбора и пару EnumRef при выключенном.
Month с включённым и Quarter с выключенным отбором допускают
одиночный ChartOfAccountsRef. Выбирайте доступную группу из
текущей схемы; все снимки проверяются при применении.

Для [прямых документных ресурсов регистров с регистратором XML 2.20](metadata-coverage.md#прямые-документные-ресурсы-регистров-с-регистратором-xml-220)
с тремя выключенными флагами доступны одиночные DocumentRef в
RecorderPosition, Nonperiodical и Second и однородная группа до
35 разных документов в RecorderPosition. Используйте текущую схему
и массив ссылок, все снимки проверяются при применении.

В [прямых ссылочных измерениях месячного и секундного регистраторов XML 2.20](metadata-coverage.md#прямые-ссылочные-измерения-месячного-и-секундного-регистраторов-xml-220)
у собственного регистра с тремя выключенными флагами Month допускает
одиночные DocumentRef, EnumRef и ChartOfAccountsRef и однородные
группы двух CatalogRef или DocumentRef; Second — одиночный
DocumentRef. Одиночный CatalogRef сохранён для обоих периодов.
Используйте текущие возможности схемы и снимки всех целей.

В [составных измерениях непериодического регистра с регистратором XML 2.20](metadata-coverage.md#составные-измерения-непериодического-регистра-с-регистратором-xml-220)
допустимы однородные группы 2–32 документов либо 2–4 справочников.
Одиночные DocumentRef тоже подтверждены; используйте предложенные
схемой типы и снимки. Другие периоды и смешанные семьи не допускаются.

В [прямом двухтипном измерении по позиции регистратора XML 2.20](metadata-coverage.md#прямое-двухтипное-измерение-по-позиции-регистратора-xml-220)
можно выбрать ровно две различные прямые ссылки CatalogRef, без
определяемого типа. Действует только для проверенного собственного
регистра с тремя выключенными флагами; используйте группу Catalog из
схемы, снимки обеих целей и JSON-план.

Для [дополнительных прямых измерений по позиции регистратора XML 2.20](metadata-coverage.md#дополнительные-прямые-измерения-по-позиции-регистратора-xml-220)
доступны группы 2–11 DocumentRef, 2 EnumRef, одиночные DocumentRef,
EnumRef и ChartOfAccountsRef, а также смешанная пара Catalog+Chart.
Только тот же проверенный собственный профиль с выключенными
флагами; используйте выбранный контракт группы и снимки всех целей.

Для [прямых документных измерений секундного независимого регистра XML 2.20](metadata-coverage.md#прямые-документные-измерения-секундного-независимого-регистра-xml-220)
с выключенными итогами срезов доступны одиночный DocumentRef при
обоих режимах MainFilterOnPeriod и группа из 2–5 ссылок только при
выключенном отборе по периоду. Опирайтесь на текущую схему;
снимки каждой цели проверяются при применении.

В [дополнительных дневных и секундных независимых измерениях XML 2.20](metadata-coverage.md#дополнительные-прямые-измерения-дневных-и-секундных-независимых-регистров-xml-220)
при выключенных итогах доступны одиночные EnumRef в обоих режимах
отбора, дневные DocumentRef (1–3 без основного отбора, одна с отбором)
и ровно две CatalogRef с основным отбором (Day и Second).
Передавайте снимки всех выбранных целей и пользуйтесь текущей схемой.

В [месячных, квартальных и годовых независимых измерениях XML 2.20](metadata-coverage.md#прямые-измерения-месячных-квартальных-и-годовых-независимых-регистров-xml-220)
при выключенных итогах срезов доступны 2 CatalogRef, одиночные EnumRef
и ChartOfAccountsRef для Month с основным отбором, 1–6 DocumentRef для
Quarter с отбором, одиночный EnumRef для Quarter без отбора и Year с
отбором. Используйте текущую схему и снимки всех выбранных целей.

В [подтверждённом большом ресурсе перечислений XML 2.20](metadata-coverage.md#большие-однородные-ресурсы-перечислений-xml-220)
группа Enum допускает до 21 прямой собственной ссылки EnumRef.
Используйте диапазон из схемы и передайте массив ссылок в план.

В [смешанных измерениях и ресурсах независимого непериодического регистра XML 2.20](metadata-coverage.md#смешанные-справочники-и-документы-независимого-непериодического-регистра-xml-220)
поддержаны 2–5 прямых различных CatalogRef и DocumentRef, не менее
одной ссылки каждого вида, в указанном собственном профиле.
Используйте именно mixedReferenceCombinations, а не однородный
предел, и передавайте снимки всех целей.

В проверенном независимом непериодическом регистре XML 2.22
[отдельная смешанная группа](metadata-coverage.md#составные-прямые-ссылки-на-справочники-и-документы-xml-222)
позволяет передать в JSON-план от двух до пяти разных прямых ссылок
на собственные справочники и документы одновременно. Используйте
`capabilities.mixedReferenceCombinations` текущего снимка,
не менее одной цели каждого указанного вида. Однородный выбор
остаётся ограничен своим диапазоном. Для этого профиля Tools
только возвращает схему, не выполняет запись.

Для того же проверенного независимого непериодического регистра
XML 2.22 `capabilities.referenceStringCombination` разрешает в плане
одну прямую ссылку на справочник или перечисление и одну строку
переменной ограниченной длины. Используйте диапазон этой возможности
(1–255 для измерения, 1–1024 для реквизита/ресурса); 0 и фиксированная
длина отвергаются. Другие владельцы сохраняют свои правила.
[Нативная проверка](metadata-coverage.md#прямая-ссылка-и-ограниченная-строка-xml-222).

Для [ресурса «Справочники и планы счетов» RecorderPosition XML 2.20](metadata-coverage.md#ресурс-справочники-и-планы-счетов-recorderposition-xml-220)
допустимы одиночный ChartOfAccountsRef или ровно две прямые ссылки:
CatalogRef и ChartOfAccountsRef. В мастере используйте соответствующую
группу, не объединяйте её со старой группой Catalog+Enum.
Все цели и их снимки проверяются при предпросмотре и применении.

Для [составного ресурса «Справочники и перечисления» XML 2.20](metadata-coverage.md#составной-ресурс-справочники-и-перечисления-xml-220)
в проверенных Nonperiodical/RecorderPosition профилях используйте
mixedReferenceCombinations из схемы: 2–3 разных прямых ссылочных
типа, содержащих хотя бы один справочник и одно перечисление.

Для [подтверждённых ресурсов RecorderPosition XML 2.20](metadata-coverage.md#составной-ресурс-справочник-и-число-recorderposition-xml-220) и [XML 2.22](metadata-coverage.md#составной-ресурс-справочник-и-число-recorderposition-xml-222)
`capabilities.referenceNumberCombination` позволяет сочетать одну
зарегистрированную собственную ссылку на справочник и число
разрядностью 1–38, масштабом 0–разрядность, любого или
неотрицательного знака. Передайте ровно два члена в JSON-плане.
Используйте границы и значение по умолчанию из этой возможности.

В ответе `metadata create-schema` признак `singleOnly: true` у варианта
из `references[]` или `capabilities.primitiveTypes[]` означает, что он должен
быть единственным элементом `request.types`. Так помечены определяемые типы,
включая составные. Передайте одну ссылку на само определение без перечисления
его компонентов. В сводной схеме регистров признак ссылки находится в
`referencesById`. Старые версии могут не передавать признак. Допустимость
выбора по-прежнему проверяет ядро при построении плана.

Другие простые типы — `boolean` и `date`. Для даты доступны
`--date-fractions date|time|date-time`, для строки — `--fixed-length`
при поддержке фиксированной длины владельцем,
для числа — `--nonnegative`. Полный набор параметров показывает
`eska metadata add --help`.

### Строка или число через Tools

Для нового обычного реквизита или колонки существующей табличной части
запросите `metadata.create_schema` с явным `kind: "attribute"`. Укажите ID
собственного справочника или документа основной конфигурации либо ID его
табличной части. Корень и дескриптор владельца должны иметь версию Designer
XML 2.20. Проверьте `writable: true` и наличие `result.requestSchemas.add`.
При отсутствии схемы остановитесь. Общий список `capabilities.primitiveTypes`
также содержит варианты для прямой команды и мастера. Ссылки на определяемые
типы по-прежнему выбираются через `metadata add`, даже если определение
содержит только строку или число. Без явного вида и в RPC
`metadata/creationSchema` эта схема для примитивов не выдаётся.

Например, для колонки количества получите схему и снимок владельца.

```sh
printf '%s\n' '{"owner":"document:Sale/tabular-section:Lines","kind":"attribute"}' |
  eska tools call metadata.create_schema
```

Подставьте `result.snapshot` вместо `SNAPSHOT` и передайте в
`metadata.add_preview` следующий JSON.

```json
{
  "request": {
    "schemaVersion": 1,
    "request": {
      "owner": "document:Sale/tabular-section:Lines",
      "snapshot": "SNAPSHOT",
      "kind": "attribute",
      "name": "Количество",
      "types": [{"kind": "number", "digits": 10, "fractionDigits": 3, "nonNegative": false}]
    }
  }
}
```

В `types` нужен ровно один элемент со всеми квалификаторами. Условия
вариантов находятся в `properties.request.properties.types.items.oneOf`
схемы `add`.

| Элемент | Допустимые значения |
| --- | --- |
| `{"kind":"string","length":200,"fixed":false}` | Переменная длина 0–1024, где 0 снимает ограничение. При `fixed:true` длина 1–100. |
| `{"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false}` | Разрядность 0–38, дробная часть от 0 до разрядности. Для неотрицательных чисел укажите `nonNegative:true`. В XML используется `xs:decimal`. |

Просмотрите `objectId`, `source`, все `changes` и `prepared`. После согласования
передайте **весь** ответ в поле `plan` вызова `metadata.add_apply --allow-write`
в том же проекте. Колонка или реквизит создаётся сразу с заданными
квалификаторами. Отдельная правка свойства не нужна. Пример 10,3 показывает
формат запроса. [Нативная проверка](measurements/metadata-creation-native-2026-11-16.md)
для четырёх мест создания охватывает строку 200 и число 15,2.

### Параметры полей регистров

Чтобы проверить доступность строки для ресурса регистра сведений
и подготовить план, укажите владельца и вид элемента.

```bash
eska metadata create-schema --owner 'information-register:СостоянияЗаймов' --kind resource
eska metadata add resource \
  --owner 'information-register:СостоянияЗаймов' --name Пояснение \
  --type string --length 100 --dry-run --no-input --format json
```

В XML 2.20 для [проверенных профилей регистров, подчинённых регистратору](metadata-coverage.md#прямой-строковый-ресурс-регистров-подчинённых-регистратору)
можно создать ресурс с единственным типом `string` переменной длины
от 0 до 1024. Значение `0` означает неограниченную длину.
В схеме `stringFixedSupported` равен `false`, а в `allowedLength`
доступен только вариант `Variable` (`value: false`).
Мастер сразу предлагает ввести длину.

Для реквизита периодического регистра укажите `attribute` в обеих командах.
Без `--kind` и `--all-kinds` схема регистра по-прежнему описывает только ресурс.

```bash
eska metadata create-schema --owner 'information-register:ИсторияЦен' --kind attribute --format json
eska metadata add attribute \
  --owner 'information-register:ИсторияЦен' --name Основание \
  --type string --length 100 --dry-run --no-input --format json
```

У [проверенных периодических регистров XML 2.20](metadata-coverage.md#прямой-строковый-реквизит-периодического-регистра-сведений)
с выключенными итогами доступна переменная строка длиной 0–1024.
У независимого дневного регистра с основным отбором по периоду и итогами
только последнего среза разрешена только переменная строка длиной 120.
Для неё `capabilities.limits.stringLengthMin`, `stringLengthMax` и
`default.length` равны 120. Проверьте `writable` и наличие `string` в
`capabilities.primitiveTypes[].default.kind`. Параметр `--fixed-length`
для этих реквизитов недоступен.

Индекс задаётся отдельной [правкой свойства](metadata-editing.md#как-собрать-запрос-из-discovery)
после создания. Сначала примените проверенный план добавления реквизита.
Для нового `objectId` вызовите `metadata inspect --object ID --format json`.
В `editing.fields` найдите поле с `schema.domain` равным `Indexing`.
При доступной записи возьмите из ответа путь поля и текущий снимок,
выберите проверенное значение из `discovery.values`. Для обычного индекса
передайте `"change":{"kind":"text","value":"Index"}` в `metadata check -`,
проверьте единственную замену `DontIndex` на `Index` и передайте тот же
запрос в `metadata apply -`. Любая следующая правка требует свежего снимка.
Границы нативной проверки приведены в [таблице профилей](metadata-coverage.md#индексирование-реквизитов-периодических-регистров).

Для [семи сочетаний режима и флагов регистра](metadata-coverage.md#ссылка-на-справочник-в-реквизите-периодического-регистра)
можно добавить реквизит с одной прямой ссылкой на справочник. Проверьте
`writable` и найдите нужный `catalog:Имя` в `references[].object`. В этом же
списке отдельно обозначены определяемые типы (`defined-type:Имя`).

```bash
eska metadata add attribute \
  --owner 'information-register:ИсторияЦен' --name Ответственный \
  --type reference --reference 'catalog:Сотрудники' \
  --dry-run --no-input --format json
```

Корень, регистр и выбранный справочник должны принадлежать одной основной
конфигурации Designer XML 2.20. Новый реквизит получает `DontIndex` и
`DontCheck`. Если после просмотра плана справочник изменился, получите
новый план и проверьте его перед записью.

Для [реквизита независимого месячного регистра](metadata-coverage.md#ссылка-на-документ-в-реквизите-периодического-регистра)
выберите в схеме `kind=attribute` и проверьте `writable=true`. Если
`MainFilterOnPeriod`, `EnableTotalsSliceFirst` и `EnableTotalsSliceLast`
равны `false`, в `references[].object` может быть доступен документ.

```bash
eska metadata add attribute \
  --owner 'information-register:ИсторияСчетов' --name ДокументОснование \
  --type reference --reference 'document:Заявка' \
  --dry-run --no-input --format json
```

Проверьте один `cfg:DocumentRef.Заявка`, `DontIndex`, `DontCheck` и снимок
`document:Заявка` в `prepared.referenceSnapshots`. Если документ изменился,
получите новый план. Для двух полей [с одним определяемым типом](metadata-coverage.md#участники-эдо-в-секундном-регистре)
запрашивайте отдельный план каждого поля по текущему снимку регистра.

Чтобы хранить ссылку на элемент плана видов характеристик (ПВХ), выберите
в `references[].object` значение `chart-of-characteristic-types:Имя`.
Для [нового реквизита регистра](metadata-coverage.md#ссылка-на-пвх-в-реквизите-периодического-регистра)
она доступна при `writable=true`, режиме `RecorderSubordinate`,
периодичности `RecorderPosition` и выключенных `MainFilterOnPeriod`,
`EnableTotalsSliceFirst`, `EnableTotalsSliceLast`.

```bash
eska metadata add attribute \
  --owner 'information-register:ИсторияОценок' --name ВидОценки \
  --type reference --reference 'chart-of-characteristic-types:ВидыОценок' \
  --dry-run --no-input --format json
```

В плане проверьте единственный тип `cfg:ChartOfCharacteristicTypesRef.ВидыОценок`
и снимок выбранного ПВХ в `prepared.referenceSnapshots`. Тип
`cfg:Characteristic.ВидыОценок` описывает возможные значения характеристики
и для этой операции недоступен.

Для [четырёх профилей независимого регистра XML 2.20](metadata-coverage.md#ссылка-на-перечисление-в-реквизите-периодического-регистра)
можно выбрать одно перечисление. В схеме реквизита проверьте `writable=true`
и возьмите идентификатор `enum:Имя` из `references[].object`.

```bash
eska metadata add attribute \
  --owner 'information-register:ИсторияРассылки' --name Статус \
  --type reference --reference 'enum:СтатусыПисем' \
  --dry-run --no-input --format json
```

В плане ожидаются один тип `cfg:EnumRef.СтатусыПисем`, `DontIndex`,
`DontCheck` и снимок `enum:СтатусыПисем` в `prepared.referenceSnapshots`.
При изменении перечисления запросите новый план. Если нужно проверять
заполнение, после создания откройте [свойства реквизита](metadata-editing.md).
Для дневного регистра с выключенным основным отбором по периоду отдельно
проверена смена `FillChecking` на `ShowError`. Значение по умолчанию этим
действием не задаётся.

Для [проверенных сочетаний периода и отбора](metadata-coverage.md#дата-в-реквизите-периодического-регистра)
можно создать реквизит типа «Дата». Проверьте `writable` и наличие
`default.kind: "date"` в `capabilities.primitiveTypes` схемы реквизита.
В `capabilities.dateFractions[].value` значение `date` означает дату,
а `dateTime` — дату и время. В командной строке им соответствуют
`--date-fractions date` и `--date-fractions date-time`.

```bash
eska metadata add attribute \
  --owner 'information-register:ИсторияЦен' --name ДействуетДо \
  --type date --date-fractions date --dry-run --no-input --format json
```

У независимого дневного регистра с основным отбором по периоду и без
итогов можно сразу указать `--date-fractions date` для даты без времени.
Без `--date-fractions` команда берёт `default.fractions` из схемы.
Если разрешены оба варианта, по умолчанию сохраняются дата и время.
Мастер предлагает выбрать состав даты только при наличии выбора.
Новый реквизит получает `DontIndex` и `DontCheck`. Время без даты,
составной тип и смена типа существующего реквизита здесь недоступны.

Для [шести профилей периодического регистра](metadata-coverage.md#булево-в-реквизите-периодического-регистра)
в основной конфигурации XML 2.20 доступен тип «Булево». В схеме
`--kind attribute` проверьте `writable: true` и значение `boolean`
в `capabilities.primitiveTypes[].default.kind`. В JSON Tools ту же
схему возвращает `metadata.create_schema` с `kind: "attribute"`.

```bash
eska metadata add attribute \
  --owner 'information-register:ИсторияЦен' --name Подтверждено \
  --type boolean --dry-run --no-input --format json > plan.json
# После проверки изменений в result.changes
eska metadata add --plan plan.json --no-input --format json
```

Новый реквизит получает один тип `xs:boolean` без квалификаторов,
`FillChecking=DontCheck` и `Indexing=DontIndex`. Если владелец изменился
или профиль перестал подходить, получите и проверьте новый план.

Для [числового реквизита периодического регистра](metadata-coverage.md#число-в-реквизите-периодического-регистра)
проверьте `writable: true` и найдите `number` в
`capabilities.primitiveTypes[].default.kind`. Выберите целиком одну запись из
`capabilities.numberQualifiers`. Например, для независимого месячного
регистра с отбором по периоду и выключенными итогами подходит число
длиной 5 с двумя знаками после запятой и без отрицательных значений.

```bash
eska metadata create-schema --owner 'information-register:Нормативы' \
  --kind attribute --format json
eska metadata add attribute \
  --owner 'information-register:Нормативы' --name Процент \
  --type number --digits 5 --fraction-digits 2 --nonnegative \
  --dry-run --no-input --format json > plan.json
# Проверьте result.changes и result.prepared перед записью
eska metadata add --plan plan.json --no-input --format json
```

Без уточнений `--type number` берёт первую тройку из схемы реквизита.
Интерактивный мастер предлагает совместимые с заданными параметрами
варианты. Если остался один, мастер использует его сразу. При передаче
JSON задайте все три поля явно. Пропуск `nonNegative` в JSON означает
`false`, поэтому для месячного регистра нужно передать `true`.

`--no-input` запрещает вопросы даже в терминале. Если данных недостаточно,
команда завершится ошибкой со списком необходимых параметров. Вызов с
полным набором параметров выполняет создание без интерактивного мастера.

## Ресурс регистра накопления

Для собственных регистров накопления видов «Остатки» и «Обороты» поддержаны
[четыре профиля Designer XML 2.20](metadata-coverage.md#числовой-ресурс-регистра-накопления).
У основной конфигурации обязателен режим блокировок `Managed`.
У самого регистра допустимы `Managed` и `Automatic`.
При выдаче схемы и применении плана ядро проверяет `ObjectBelonging` и
`ExtendedConfigurationObject` из MDClasses непосредственно у объекта и
в его `Properties`. Любой из этих маркеров у конфигурации или регистра
закрывает запись. Документ с таким маркером не подходит в качестве
регистратора. Для ресурса достаточно одного подходящего документа.
Сначала проверьте `writable` и `numberQualifiers` у конкретного владельца.

```sh
eska metadata create-schema --owner 'accumulation-register:Продажи' --all-kinds --format json
eska metadata add resource --owner 'accumulation-register:Продажи' \
  --name Сумма --type number --digits 15 --fraction-digits 2 \
  --dry-run --no-input --format json > plan.json
```

Сверьте владельца, снимок, UUID и вставку в плане. Для применения
просмотренного плана выполните `eska metadata add --plan plan.json --no-input`.
При конфликте проверьте текущий XML и заново рассмотрите изменения.
Не повторяйте запись автоматически.

Одиночная схема с `--kind resource` и без него использует ту же тройку,
что и `--all-kinds`. Для `--type number` это также значения по умолчанию.
В `request.types` передавайте один элемент
`{"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false}`.
Ядро записывает `FillChecking=DontCheck` и пропускает `Indexing`.
Оба свойства исключены из параметров создания. Добавление такого ресурса
через общие команды создания и копирования дочерних объектов закрыто.

## Измерение регистра накопления

Для [регистров «Остатки» и «Обороты»](metadata-coverage.md#измерение-регистра-накопления)
допустимы режимы блокировок `Automatic` и `Managed` при `Managed` у корня.
Выберите `dimension` и одну ссылку из `references[].object` на справочник
или перечисление. В общей схеме проверьте, что в `availableKinds` есть
`dimension`. По индексу `kindOptions[].typeSet` найдите набор измерения,
затем сопоставьте его `referenceIds` с `referencesById`. По умолчанию команда
показывает только ресурс.

Если схема предлагает справочник `catalog:F_Slices`, план можно получить так.

```sh
eska metadata create-schema --owner 'accumulation-register:F_AccumBalance' --kind dimension
eska metadata add dimension --owner 'accumulation-register:F_AccumBalance' \
  --name SliceKey --type reference --reference 'catalog:F_Slices' \
  --dry-run --format json --no-input > dimension-plan.json
```

Если в схеме есть перечисление `enum:СостоянияПроверки`, для того же поля
можно выбрать его вместо справочника.

```sh
eska metadata add dimension --owner 'accumulation-register:F_AccumBalance' \
  --name SliceKey --type reference --reference 'enum:СостоянияПроверки' \
  --dry-run --format json --no-input > enum-dimension-plan.json
```

Проверьте путь, единственную вставку после последнего измерения, имя поля,
тип и UUID. Для второго примера ожидается `cfg:EnumRef.СостоянияПроверки`.
Согласуйте один план. Для перечисления в том же проекте выполните
`eska metadata add --plan enum-dimension-plan.json --no-input --format json`,
для справочника —
`eska metadata add --plan dimension-plan.json --no-input --format json`.
Неинтерактивная запись этого измерения требует плана. В мастере требуется
подтверждение. Изменение состава измерений влияет на группировку итогов.
Команда меняет XML, загрузку и проверку данных в базе выполняют отдельно.

Для автоматизации используйте [Tools](tools-preview-apply.md).
`metadata.create_schema` с `kind: "dimension"` или `allKinds: true` возвращает
`result.requestSchemas.add` при доступной операции. Передайте объект по этой
схеме в поле `request` инструмента `metadata.add_preview`. Внутри конверта
`schemaVersion: 1` укажите `request.owner`, `request.snapshot`, `request.kind`,
`request.name` и `request.types`. Для справочника массив типов равен
`[{"kind":"reference","object":"catalog:F_Slices"}]`, для перечисления —
`[{"kind":"reference","object":"enum:СостоянияПроверки"}]`. После согласования
передайте весь ответ preview в `plan` инструмента
`metadata.add_apply --allow-write`.

В `prepared.referenceSnapshots` закреплены XML корня, выбранного документа
и цели ссылки по их ID. Снимок владельца находится в `prepared.request.snapshot`,
а `prepared.projectSnapshot` привязывает план к каталогу исходников.
После правки любого из этих файлов или переноса проекта получите новый план.
Это относится и к изменению текста или порядка значений перечисления.
При применении CLI также сверяет весь результат с заново построенным
предпросмотром, включая отображаемые путь, диапазон и текст.

## Реквизит регистра накопления

Тип нового `attribute` зависит от режима регистра и уже имеющихся полей.
Допускается один тип в основной конфигурации Designer XML 2.20 с
`CompatibilityMode=Version8_3_27` и блокировками `Managed` у корня.
Для EnumRef требуется прямая ссылка на собственное перечисление с двумя значениями.

| Регистр | Блокировки | Реквизиты до добавления | Новый тип | Место вставки |
| --- | --- | --- | --- | --- |
| Turnovers | Automatic | Нет | EnumRef | После ресурса |
| Turnovers | Automatic | Один `PriorDate` без времени | Date, Boolean или Number(15,2,Any) | После `PriorDate` |
| Balance | Managed | Один `PriorState` с тем же EnumRef | EnumRef | После `PriorState` |
| Turnovers | Managed | Один `PriorState` с тем же EnumRef | EnumRef | После `PriorState` |

Во всех строках перед реквизитами нужен один ресурс `decimal(10,0,Any)`,
после них одно измерение со ссылкой на неиерархический справочник без
владельцев. У регистра обязательны `EnableTotalsSplitting=true`,
`FullTextSearch=DontUse`, `UseStandardCommands=true` и
`IncludeHelpInContents=false`. В корне должны быть объявлены ровно два
документа. Оба должны разрешать проведение и прямо ссылаться на этот
регистр в `RegisterRecords`. Защищённые и заимствованные объекты, расширения,
`Balance/Automatic` и XML 2.22 для этой операции недоступны.

Запросите отдельную схему и проверьте `writable: true`. Для ссылки найдите
нужный ID в `references` и сохраните первый план в новом файле.

```sh
eska metadata create-schema --owner 'accumulation-register:F_AccumTurnovers' --kind attribute
eska metadata add attribute --owner 'accumulation-register:F_AccumTurnovers' \
  --name ProbeState --type reference --reference 'enum:СостоянияПроверки' \
  --dry-run --no-input --format json > attribute-plan.json
```

Проверьте путь и единственную вставку перед измерением. В реквизите
`FillChecking=DontCheck`, за `ChoiceHistoryOnInput=Auto` идут
`Indexing=DontIndex` и `FullTextSearch=Use`. После согласования выполните
`eska metadata add --plan attribute-plan.json --no-input --format json`.
При конфликте запись отменяется. Проверьте изменения вручную до нового
планирования. Меняется только дескриптор регистра. Загрузка в базу и проверка
сохранности движений и итогов выполняются отдельно.

В строке с `PriorDate` выберите **один** вариант из
`capabilities.primitiveTypes`. Список `references` пуст. Новый реквизит
вставляется после `PriorDate` перед измерением. После вставки
ещё один реквизит по этому профилю добавить нельзя.
CLI и Tools предлагают три типа. В RPC Булево доступно с
[API 1.137](ide-protocol.md#api-1137-булево-в-реквизите-регистра-накопления),
Число с [API 1.138](ide-protocol.md#api-1138-число-в-реквизите-регистра-накопления).

| Новый тип | Элемент массива `types` | XML внутри `Type` |
| --- | --- | --- |
| Дата без времени | `{"kind":"date","fractions":"date"}` | `xs:dateTime` с `DateFractions=Date` |
| Булево | `{"kind":"boolean"}` | Только `<v8:Type>xs:boolean</v8:Type>` |
| Число | `{"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false}` | `xs:decimal` с `Digits=15`, `FractionDigits=2`, `AllowedSign=Any` |

Для даты CLI берёт `date` из `default.fractions`, если опустить
`--date-fractions`. В JSON точность обязательна. У Булево нет квалификаторов.
Время, дата со временем и составные типы недоступны.

Для Числа CLI берёт из схемы 15 цифр, из них две после запятой.
В JSON передайте все три квалификатора, включая `nonNegative:false`.
Другие точность, масштаб и ограничение знака недоступны.

```sh
eska metadata add attribute --owner 'accumulation-register:F_AccumTurnovers' \
  --name ProbeNumber --type number --digits 15 --fraction-digits 2 \
  --dry-run --no-input --format json > number-plan.json
```

После проверки примените сохранённый ответ один раз командой
`eska metadata add --plan number-plan.json --no-input --format json`.
[Границы проверки Числа в 1С](metadata-coverage.md#реквизит-регистра-накопления-типа-число).

Пример для Булево на исходном регистре с одним `PriorDate`.

```sh
eska metadata add attribute --owner 'accumulation-register:F_AccumTurnovers' \
  --name ProbeBoolean --type boolean --dry-run --no-input --format json > boolean-plan.json
```

После проверки примените именно этот ответ один раз командой
`eska metadata add --plan boolean-plan.json --no-input --format json`.
[Ручной контроль Булево](metadata-coverage.md#реквизит-регистра-накопления-типа-булево)
пройден, как и загрузка точного результата первого плана ESKA в 1С
8.3.27.2342 и приёмка в VS Code на этом профиле.

Пример для даты на том же исходном регистре.

```sh
eska metadata add attribute --owner 'accumulation-register:F_AccumTurnovers' \
  --name ProbeDate --type date --date-fractions date \
  --dry-run --no-input --format json > date-attribute-plan.json
```

После проверки примените тот же план командой
`eska metadata add --plan date-attribute-plan.json --no-input --format json`.
Для даты ранее проверялись CLI, Tools, RPC и Explorer. Нативная проверка описана
в [матрице покрытия](metadata-coverage.md#реквизит-регистра-накопления-типа-дата).

У существующего реквизита можно [изменить в XML](metadata-editing.md#поддерживаемая-область)
`Indexing` и `FillChecking`. Применение этих изменений к заполненной базе 1С
не проверено. Тип существующего реквизита доступен только для чтения.
Для добавления реквизита в обоих профилях `Managed` у `PriorState` по-прежнему
требуются `Indexing=DontIndex` и `FillChecking=DontCheck`.

Для Tools берите `result.requestSchemas.add` из ответа `metadata.create_schema`
с `kind: "attribute"`. В общей схеме этому виду соответствует
`result.requestSchemas.addAttribute`, а `add` сохраняется за измерением.
В `metadata.add_preview` передайте полный конверт в поле `request`,
затем в `metadata.add_apply --allow-write` весь ответ preview в поле `plan`.
Снимки включают каталог проекта и владельца. Для ссылки `referenceSnapshots`
содержит корень, оба документа, справочник измерения и выбранное перечисление.
Для даты, Булево и Числа в `referenceSnapshots` входят только корень конфигурации, оба
документа-регистратора и справочник измерения.

## Виды полей регистра за один запрос

Для регистра сведений или накопления основной конфигурации можно получить все варианты сразу.
Укажите `--owner` и выберите один режим, `--all-kinds` или `--kind ВИД`.

```bash
eska metadata create-schema --owner 'information-register:ИсторияЦен' --all-kinds |
  jq '.result as $s | $s.kindOptions[] |
      {kind: .value, writable, types: $s.typeSets[.typeSet]}'
```

В общем ответе `defaultKind: "resource"` объясняет прежнее поведение
одиночного запроса. `kindRequired: true` означает, что для создания нужно
явно выбрать вид. Повторять запрос схемы после выбора не требуется.

1. Проверьте `availableKinds`. Список содержит только виды с `writable: true`
   у этого владельца. Если он пуст, `writable` всего ответа равен `false`.
   Остановитесь, даже если в описании вида видны типы.
2. Найдите вид в `kindOptions[]` по `value` (`resource`, `dimension` или
   `attribute`). Здесь же даны `metadataKind`, подписи на обоих языках,
   `writable` и индекс `typeSet` с нуля. В списке могут оставаться недоступные виды.
   Реквизит накопления появляется только при выполнении условий его профиля.
   Когда доступна схема `addAttribute`, у каждого вида со схемой добавления
   есть необязательный `requestSchemaPointer`. Это JSON Pointer от корня
   полного ответа. Для реквизита он равен `/result/requestSchemas/addAttribute`,
   для доступного измерения — `/result/requestSchemas/add`. Если есть только
   `add`, сохраняется прежний ответ без указателей. В сеансе IDE без права
   записи отсутствуют и схемы добавления, и указатели.
3. В `typeSets[typeSet].capabilities` действуют те же ограничения, что и
   при явном `--kind`. Выбирайте тип из `primitiveTypes` с его `default`,
   пределами и квалификаторами либо ссылку из `typeSets[typeSet].referenceIds`.
   Пустой список примитивов допускает наличие ссылок. Для каждой ссылки
   `referencesById[id]` содержит описание из одиночной схемы. Само присутствие
   в этом словаре не даёт права использовать ссылку для другого вида.
   Одинаковые наборы хранятся один раз. Индексы относятся к текущему ответу.
4. Передайте выбранный вид в `metadata add` или `request.kind` и используйте
   общий `snapshot` владельца. `owner`, `languages`, `fieldCaptions` и
   [контекст XML](metadata-authoring.md#контекст-designer-xml) также общие.
   Предпросмотр проверяет выбранные цели ссылок и формирует снимки для плана.
   После изменения владельца получите новую схему.

Например, у собственного независимого непериодического регистра при XML
корня и регистра 2.20 для измерения допустима длина строки от 1 до 255.
У ресурса и реквизита доступен также `valueStorage`, у измерения его нет.
Для других профилей проверьте ответ для конкретного владельца.

## Discovery, предварительный просмотр и применение плана

ИИ и скрипты могут получить допустимые операции, типы, ограничения и defaults:

```bash
eska metadata create-schema
eska metadata create-schema --owner 'document:ВыдачаЗайма'
```

Для конкретного владельца ответ содержит `snapshot`, доступность записи,
виды создаваемых элементов, ссылки на объекты конфигурации и её языки.
Поле [`xmlContext`](metadata-authoring.md#контекст-designer-xml) сообщает
версии корня и файла владельца, целевую платформу, режим совместимости
и происхождение профиля. Без `--owner` доступны статические возможности,
проект не открывается и контекст помечается `unavailable`.
Состав поддержанных операций проверяет ядро; клиент не должен выводить его
из внешнего вида дерева или самостоятельно конструировать XML.

Чтобы сначала рассмотреть точные изменения и затем применить их:

```bash
eska metadata add attribute \
  --owner 'document:ВыдачаЗайма' --name Проверено --type boolean \
  --dry-run --no-input --format json > create-plan.json

eska metadata add --plan create-plan.json --no-input --format json
```

`--dry-run` не записывает исходники. Ответ включает вычисленные замены
UTF-8 байтов, путь относительно каталога исходников, исходный снимок и
`prepared` с семантическим запросом и выделенными UUID. Сохранённый план
применяется с теми же UUID. `expectedOutputSnapshot` проверяет точное
совпадение получаемого XML с предварительным просмотром.
`--plan -` принимает сохранённый ответ через stdin. Повторная проверка
`--plan create-plan.json --dry-run --format json` сохраняет выделенные UUID
и заново проверяет план без записи.

Для прямых ссылок, в том числе внутри составного типа, `prepared` содержит
`referenceSnapshots`. В этом объекте каждому точному идентификатору цели
соответствует SHA-256 её XML-дескриптора. Замена UUID при том же имени
или другая правка файла вызывает конфликт при повторной проверке плана.
Для обычного реквизита с явным `DontIndex` здесь также закреплён снимок
`Configuration.xml` по ID конфигурации. Перед применением `--plan` сверяет
путь и вставку с заново построенным планом. Если старый план предлагал
вставку без этого свойства, получите новый предпросмотр.
Для старого плана прямой ссылки без снимков нужен новый предварительный
просмотр. Без прямых ссылок поле отсутствует. Определяемые типы сохраняют
отдельные снимки `definedTypeSnapshot` и, для ссылки, `definedTypeTargetSnapshot`.

`--snapshot TOKEN` у обычной команды задаёт только предусловие исходного
файла. Для применения именно рассмотренного плана используйте `--plan`.
После внешней правки старый план отклоняется; нужно получить новый preview.

## JSON-запросы

Составные типы и несколько локализаций можно передать через `--input FILE`.
`--input -` читает запрос из stdin. Пример для реквизита с двумя типами:

```json
{
  "schemaVersion": 1,
  "request": {
    "owner": "document:ВыдачаЗайма",
    "snapshot": "Значение snapshot из create-schema для этого владельца",
    "kind": "attribute",
    "name": "Основание",
    "synonyms": [{"language": "ru", "content": "Основание"}],
    "comment": "",
    "types": [
      {"kind": "string", "length": 200, "fixed": false},
      {"kind": "reference", "object": "catalog:Договоры"}
    ]
  }
}
```

```bash
eska metadata add --input request.json --dry-run --no-input --format json
```

У `number` поля `digits`, `fractionDigits`, `nonNegative`; у `date` —
`fractions` со значениями `date`, `time`, `dateTime`; у `boolean` дополнительных
полей нет. Для `table-part` список `types` пустой. Неизвестные поля и
неприменимые параметры отклоняются, а не игнорируются.

Машинный ответ сохраняет общую оболочку `{schema_version:1,result:...}`
либо `{schema_version:1,error:{kind,details}}`. JSON не зависит от `--lang`.
Успех имеет exit code `0`, ошибка операции — `1`, неверный синтаксис
параметров — `2`. У новых `add` по умолчанию человекочитаемый вывод;
прежние команды `inspect`, `check`, `apply` сохраняют JSON по умолчанию.
`add` поддерживает `--format human`; `create-schema` и прежние операции
используют JSON. Новые команды объектов и форм описаны отдельно.
Запрос и сохранённый план ограничены 1 МиБ.

## Сохранность и границы

Создание проверяет владельца, имена, типы, ссылки, UUID и ограничения записи.
Все остальные байты исходника, включая BOM, окончания строк и неизвестные
XML-элементы, сохраняются. Коллизия имени не превращается в перезапись.
У табличной части ядро создаёт также внутренние идентификаторы её типов.
`ConfigDumpInfo.xml` ради этой операции не переписывается.

Создание не включается в историю скалярного Undo/Redo: обратная операция
удаляет элемент и требует отдельной проверки появившихся ссылок. Старая
история свойств изменённого дескриптора сбрасывается, чтобы её повтор не
удалил созданный элемент. Прежнее редактирование свойств остальных объектов
продолжает работать.

При `creation_committed_refresh_required` исходник уже записан. После этой
ошибки или обрыва соединения сначала проверьте объект через `metadata inspect`;
автоматически повторять создание нельзя.

Команда меняет только исходники. Обновление тестовой базы выполняется
отдельной [операцией применения изменений](run-debug.md). Отчёт о проверке
настоящей платформой и подтверждённые ограничения находятся в
[нативной приёмке](measurements/metadata-creation-native-2026-11-16.md).

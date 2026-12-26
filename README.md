# ESKA

[![Release-plz](https://github.com/odineska/eska/actions/workflows/release-plz.yml/badge.svg)](https://github.com/odineska/eska/actions/workflows/release-plz.yml)
[![Binaries](https://github.com/odineska/eska/actions/workflows/release.yml/badge.svg)](https://github.com/odineska/eska/actions/workflows/release.yml)
[![OpenYellow](https://openyellow.openintegrations.dev/data/badges/1086457908.svg)](https://openyellow.org/grid?filter=top&repo=1086457908)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

ESKA — инструменты для разработки на **1С:Предприятии** из исходников **Designer XML**: конфигураций, расширений, внешних обработок и отчётов. Используйте `eska` как общую команду в терминале, отдельные утилиты в CI и ESKA: 1C Explorer для работы в редакторе.

**ESKA — экспериментальный проект.** Команды и интерфейсы могут меняться. Перед применением к рабочим исходникам проверьте нужный сценарий на копии проекта.

[Установка](https://odineska.tech/eska/) · [Готовые бинарники](https://github.com/odineska/eska/releases/latest) · [Руководство](docs/user-guide.md) · [Справочник CLI](https://odineska.tech/eska/docs/cli/)

## ИИ-агенты и скрипты

Начните с **[`eska tools list`](docs/cli-reference.md#command-eska-tools-list)**. Даже без проекта команда вернёт JSON-каталог инструментов, их входные схемы и эффекты. Для первого запроса из каталога подключённого проекта нужен также `eska-project`.

```sh
eska tools list
printf '%s\n' '{"limit":5}' | eska tools call metadata.list
```

Берите ID из `result.objects[].id.objectId`. Каталог охватывает часть CLI. Для остальных операций смотрите `eska metadata --help`. Сначала проверьте схему и предпросмотр. Разрешайте `write` флагом `--allow-write` только для согласованного вызова. Для пар preview и apply следуйте [описанию workflow](docs/tools-preview-apply.md). Не повторяйте запись автоматически. [Границы записи и форматы запросов](docs/cli-reference.md#command-eska-tools-call).

## ESKA: 1C Explorer

Расширение для VS Code и VSCodium позволяет:

- Просматривать дерево метаданных, искать объекты по имени и переходить от свойств к исходному XML и модулям.
- Редактировать поддерживаемые свойства, управляемые формы и запросы, в том числе запросы внутри BSL. Предпросмотр формы статический: код BSL в нём не выполняется.
- Смотреть Git-изменения по объектам 1С и визуально сравнивать версии управляемой формы.
- Получать подсказки, переходы к определениям и диагностику BSL через отдельный [BSL Analyzer](https://github.com/itrous/bsl-analyzer).
- Запускать и отлаживать 1С из редактора при настроенном профиле базы и доступной платформе.

[Установить из Open VSX](https://open-vsx.org/extension/1c-tooling/eska-explorer) · [Репозиторий Explorer](https://github.com/odineska/eska-vscode-explorer) · [Руководство по Explorer](https://odineska.tech/eska/docs/explorer/)

## Команды `eska`

| Задача | Команды |
| --- | --- |
| Начать проект | `new` создаёт каркас, `init` подключает готовую выгрузку, `clone` клонирует Git-репозиторий. |
| Работать с метаданными | `metadata` читает, создаёт и изменяет поддерживаемые объекты и формы. `add` подключает БСП к внешней обработке или отчёту. |
| Проверять и форматировать | `check` проверяет структуру Designer XML и анализирует BSL; `fmt` форматирует BSL и запросы. |
| Работать с Git | `status`, `diff`, `history`, `monitor` показывают состояние, изменения и историю. `start`, `finish`, `switch`, `save` работают с задачами, ветками и коммитами. `shelve`, `unshelve`, `shelves` управляют полками вручную. |
| Собирать и импортировать | `build` собирает CF, CFE, EPF и ERF; `import` обновляет исходники проекта из файла поставки. `platform list` показывает найденные платформы, `clean` удаляет служебную базу сборки, `patch` собирает патч для поддерживаемых изменений общих модулей. |
| Работать с тестовой базой | `run` запускает клиент 1С; `apply` показывает и применяет изменения к тестовой базе; `extension` управляет её расширениями. |
| Настроить и обслуживать | `doctor` проверяет окружение, `config` управляет глобальными настройками, `version` читает или меняет версию проекта 1С, `update` обновляет установку ESKA. Версию самой утилиты показывает `eska --version`. |

Подробности: `eska --help` или `eska <команда> --help`.

## Отдельные утилиты

Утилиты можно использовать **в составе полного комплекта ESKA или по отдельности**. В полном комплекте доступны оба варианта запуска: через общую команду (`eska fmt`, `eska check`) или напрямую (`eska-fmt`, `eska-check`). Для отдельного сценария, например форматирования в CI, можно установить только нужную утилиту из [GitHub Releases](https://github.com/odineska/eska/releases/latest). Общая команда `eska` для прямого запуска не нужна.

| Утилита | Что делает |
| --- | --- |
| [`eska-project`](docs/project-cli.md) | Подключает и проверяет выгрузку, работает с метаданными и обслуживает дерево и редакторы Explorer. Пример: `eska-project validate --format json`. |
| [`eska-check`](docs/check-cli.md) | Проверяет XML и BSL в CI, выдаёт отчёт. Для анализа нужен совместимый `bsl-analyzer-app`; платформа 1С не нужна. Пример: `eska-check --format json`. |
| [`eska-fmt`](docs/formatting.md) | Форматирует BSL и язык запросов 1С (SDBL). Не требует платформы или анализатора. Пример: `eska-fmt Module.bsl --check`. |
| [`eska-build`](docs/build-tool.md) | Собирает и распаковывает CF, CFE, EPF и ERF, находит платформу и обслуживает базу сборки. Для нативной сборки и распаковки нужна 1С с `ibcmd`. Пример: `eska-build build --dry-run`. |
| [`eska-vcs`](docs/vcs-tool.md) | Работает с Git: состояние, история, ветки, коммиты и полки. Семантическое сравнение показывает изменения по объектам 1С. Пример: `eska-vcs diff --semantic`. |
| [`eska-debug`](docs/eska-debug-standalone.md) | Адаптер отладки 1С по HTTP для Explorer и других DAP-клиентов: точки останова, стек вызовов и переменные. Самостоятельный вход для DAP-клиента: `eska-debug standalone`. |

## Подключить выгрузку

Если исходники уже лежат в `my-project/src`, выполните из родительского каталога:

```sh
eska-project init ./my-project --source src
eska-project --project-dir ./my-project validate
```

Затем откройте `my-project` в Explorer или продолжите из терминала. Для проверки форматирования используйте `eska fmt --check`, а для проверки структуры и анализа BSL — `eska check`.

## Благодарности

Спасибо команде [BSL Analyzer](https://github.com/itrous/bsl-analyzer) за открытый анализатор BSL. Его языковой сервер даёт Explorer подсказки, навигацию и диагностику, а `eska check` использует анализатор для проверки кода в CI. [Выпуски BSL Analyzer](https://github.com/itrous/bsl-analyzer/releases).

[Оглавление документации](docs/README.md) · [Сообщить об ошибке](https://github.com/odineska/eska/issues) · [Лицензия Apache-2.0](LICENSE)

//! Configurator collections are explicit; XML serialization and directory order are unrelated.

use super::METADATA_ORDER;
use crate::project::{
    ProjectType,
    designer_source::DesignerSource,
    metadata_model::{MetadataKind, ModuleRole, ObjectId},
};

/// A schema belongs to a manifest-validated project, including its logical root identity.
#[derive(Clone, Debug)]
pub struct ConfiguratorSchema {
    project_type: ProjectType,
    root: Option<ObjectId>,
}

/// Catalogs and characteristic/calculation type plans share this ordered child layout.
const CATALOG_COLLECTIONS: &[MetadataKind] = &[
    MetadataKind::PredefinedItem,
    MetadataKind::Attribute,
    MetadataKind::TabularSection,
    MetadataKind::Form,
    MetadataKind::Command,
    MetadataKind::Template,
];

const CALCULATION_REGISTER_COLLECTIONS: &[MetadataKind] = &[
    MetadataKind::Dimension,
    MetadataKind::Resource,
    MetadataKind::Attribute,
    MetadataKind::Recalculation,
    MetadataKind::Form,
    MetadataKind::Command,
    MetadataKind::Template,
];

const EXTERNAL_SOURCE_COLLECTIONS: &[MetadataKind] = &[
    MetadataKind::ExternalDataTable,
    MetadataKind::ExternalDataCube,
    MetadataKind::ExternalDataFunction,
];
const CUBE_COLLECTIONS: &[MetadataKind] = &[
    MetadataKind::ExternalDimensionTable,
    MetadataKind::Dimension,
    MetadataKind::Resource,
    MetadataKind::Form,
    MetadataKind::Command,
    MetadataKind::Template,
];

const EXTERNAL_TABLE_COLLECTIONS: &[MetadataKind] = &[
    MetadataKind::ExternalDataField,
    MetadataKind::Form,
    MetadataKind::Command,
    MetadataKind::Template,
];

impl ConfiguratorSchema {
    /// Single-kind structural subtrees are displayed directly, without an extra virtual level.
    #[must_use]
    pub const fn has_direct_children(kind: MetadataKind) -> bool {
        matches!(
            kind,
            MetadataKind::TabularSection
                | MetadataKind::Subsystem
                | MetadataKind::HTTPService
                | MetadataKind::URLTemplate
                | MetadataKind::WebService
                | MetadataKind::Operation
                | MetadataKind::IntegrationService
                | MetadataKind::Sequence
                | MetadataKind::Recalculation
                | MetadataKind::PredefinedItem
        )
    }

    /// Select the schema from a checked manifest, never from the source directory's name.
    #[must_use]
    pub fn for_source(source: &DesignerSource) -> Self {
        Self::for_root(
            source.project().configuration().project_type(),
            Some(source.root().id().clone()),
        )
    }

    /// Select a snapshot schema; standalone child descriptors omit the project root.
    #[must_use]
    pub const fn for_root(project_type: ProjectType, root: Option<ObjectId>) -> Self {
        Self { project_type, root }
    }

    /// Expose the checked project type to consumers without inferring it from metadata aliases.
    #[must_use]
    pub const fn project_type(&self) -> ProjectType {
        self.project_type
    }

    /// Configuration and extension roots have sections; external roots are ordinary owners.
    #[must_use]
    pub fn has_root_sections(&self, id: &ObjectId) -> bool {
        self.root.as_ref() == Some(id)
            && matches!(
                self.project_type,
                ProjectType::Configuration | ProjectType::Extension
            )
    }

    /// Only the actual external-object root bypasses the module group, never a nested descriptor root.
    #[must_use]
    pub(in crate::project) fn has_direct_modules(&self, owner: &ObjectId) -> bool {
        self.root.as_ref() == Some(owner)
            && matches!(
                self.project_type,
                ProjectType::Report | ProjectType::Processing
            )
    }

    /// Classes nested under Common, in the same order used by semantic diff.
    pub fn common_collections() -> impl Iterator<Item = MetadataKind> {
        METADATA_ORDER
            .iter()
            .copied()
            .skip(1)
            .take_while(|kind| *kind != MetadataKind::Constant)
    }

    /// Applied root sections; numerators and sequences belong inside Documents.
    pub fn root_collections() -> impl Iterator<Item = MetadataKind> {
        METADATA_ORDER
            .iter()
            .copied()
            .skip_while(|kind| *kind != MetadataKind::Constant)
            .filter(|kind| {
                !matches!(
                    kind,
                    MetadataKind::DocumentNumerator | MetadataKind::Sequence
                )
            })
    }

    /// Apply manifest-specific differences only to the actual project root.
    #[must_use]
    pub fn owner_collections(
        &self,
        owner: &ObjectId,
        kind: MetadataKind,
    ) -> &'static [MetadataKind] {
        if self.root.as_ref() == Some(owner) && self.project_type == ProjectType::Processing {
            return &[
                MetadataKind::Attribute,
                MetadataKind::TabularSection,
                MetadataKind::Form,
                MetadataKind::Template,
            ];
        }
        Self::collections(kind)
    }

    /// Ordered collections of each supported class; leaf cases are deliberately exhaustive.
    #[must_use]
    pub const fn collections(kind: MetadataKind) -> &'static [MetadataKind] {
        use MetadataKind::{
            Attribute, Command, Dimension, Form, PredefinedItem, Resource, TabularSection, Template,
        };
        match kind {
            MetadataKind::Catalog
            | MetadataKind::ChartOfCharacteristicTypes
            | MetadataKind::ChartOfCalculationTypes => CATALOG_COLLECTIONS,
            PredefinedItem => &[PredefinedItem],
            MetadataKind::Document
            | MetadataKind::DataProcessor
            | MetadataKind::Report
            | MetadataKind::ExchangePlan
            | MetadataKind::BusinessProcess => {
                &[Attribute, TabularSection, Form, Command, Template]
            }
            MetadataKind::ChartOfAccounts => &[
                PredefinedItem,
                Attribute,
                MetadataKind::AccountingFlag,
                MetadataKind::ExtDimensionAccountingFlag,
                TabularSection,
                Form,
                Command,
                Template,
            ],
            MetadataKind::Task => &[
                MetadataKind::AddressingAttribute,
                Attribute,
                TabularSection,
                Form,
                Command,
                Template,
            ],
            MetadataKind::InformationRegister
            | MetadataKind::AccumulationRegister
            | MetadataKind::AccountingRegister => {
                &[Dimension, Resource, Attribute, Form, Command, Template]
            }
            MetadataKind::CalculationRegister => CALCULATION_REGISTER_COLLECTIONS,
            MetadataKind::Enum => &[MetadataKind::EnumValue, Form, Command, Template],
            MetadataKind::DocumentJournal => &[MetadataKind::Column, Form, Command, Template],
            MetadataKind::FilterCriterion => &[Form, Command],
            MetadataKind::SettingsStorage => &[Form],
            MetadataKind::Sequence | MetadataKind::Recalculation => &[Dimension],
            MetadataKind::TabularSection => &[Attribute],
            MetadataKind::Subsystem => &[MetadataKind::Subsystem],
            MetadataKind::HTTPService => &[MetadataKind::URLTemplate],
            MetadataKind::URLTemplate => &[MetadataKind::Method],
            MetadataKind::WebService => &[MetadataKind::Operation],
            MetadataKind::Operation => &[MetadataKind::Parameter],
            MetadataKind::ExternalDataSource => EXTERNAL_SOURCE_COLLECTIONS,
            MetadataKind::ExternalDataCube => CUBE_COLLECTIONS,
            MetadataKind::ExternalDataTable | MetadataKind::ExternalDimensionTable => {
                EXTERNAL_TABLE_COLLECTIONS
            }
            MetadataKind::Queue => &[Dimension, Attribute],
            MetadataKind::IntegrationService => &[MetadataKind::IntegrationServiceChannel],
            MetadataKind::Configuration
            | MetadataKind::ExternalDataFunction
            | MetadataKind::ExternalDataField
            | MetadataKind::Bot
            | MetadataKind::CommandGroup
            | MetadataKind::CommonAttribute
            | MetadataKind::CommonCommand
            | MetadataKind::CommonForm
            | MetadataKind::CommonModule
            | MetadataKind::CommonPicture
            | MetadataKind::CommonTemplate
            | MetadataKind::Constant
            | MetadataKind::DefinedType
            | MetadataKind::DocumentNumerator
            | MetadataKind::EventSubscription
            | MetadataKind::FunctionalOption
            | MetadataKind::FunctionalOptionsParameter
            | MetadataKind::Language
            | MetadataKind::Role
            | MetadataKind::ScheduledJob
            | MetadataKind::SessionParameter
            | MetadataKind::Style
            | MetadataKind::StyleItem
            | MetadataKind::PaletteColor
            | MetadataKind::WebSocketClient
            | MetadataKind::WSReference
            | MetadataKind::XDTOPackage
            | MetadataKind::Form
            | MetadataKind::Template
            | MetadataKind::Command
            | MetadataKind::Attribute
            | MetadataKind::Dimension
            | MetadataKind::Resource
            | MetadataKind::Requisite
            | MetadataKind::EnumValue
            | MetadataKind::AccountingFlag
            | MetadataKind::ExtDimensionAccountingFlag
            | MetadataKind::Column
            | MetadataKind::Method
            | MetadataKind::Parameter
            | MetadataKind::IntegrationServiceChannel
            | MetadataKind::AddressingAttribute => &[],
        }
    }

    /// Applicable modules in display order, not a claim that their BSL files exist.
    #[must_use]
    pub fn modules(&self, owner: &ObjectId, kind: MetadataKind) -> &'static [ModuleRole] {
        use ModuleRole::{Manager, Module, Object, RecordSet};
        if self.has_direct_modules(owner) {
            return &[Object];
        }
        match kind {
            MetadataKind::Configuration => &[
                ModuleRole::ManagedApplication,
                ModuleRole::OrdinaryApplication,
                ModuleRole::Session,
                ModuleRole::ExternalConnection,
            ],
            MetadataKind::Catalog
            | MetadataKind::Document
            | MetadataKind::DataProcessor
            | MetadataKind::Report
            | MetadataKind::ExchangePlan
            | MetadataKind::ChartOfAccounts
            | MetadataKind::ChartOfCharacteristicTypes
            | MetadataKind::ChartOfCalculationTypes
            | MetadataKind::BusinessProcess
            | MetadataKind::Task => &[Object, Manager],
            MetadataKind::InformationRegister
            | MetadataKind::AccumulationRegister
            | MetadataKind::AccountingRegister
            | MetadataKind::CalculationRegister => &[Manager, RecordSet],
            MetadataKind::Constant => &[ModuleRole::ValueManager, Manager],
            MetadataKind::Sequence | MetadataKind::Recalculation => &[RecordSet],
            MetadataKind::Enum
            | MetadataKind::DocumentJournal
            | MetadataKind::FilterCriterion
            | MetadataKind::SettingsStorage
            | MetadataKind::ExternalDataTable
            | MetadataKind::ExternalDataCube
            | MetadataKind::ExternalDimensionTable => &[Manager],
            MetadataKind::CommonModule
            | MetadataKind::CommonForm
            | MetadataKind::Form
            | MetadataKind::WebService
            | MetadataKind::HTTPService
            | MetadataKind::IntegrationService
            | MetadataKind::Bot
            | MetadataKind::WebSocketClient => &[Module],
            MetadataKind::CommonCommand | MetadataKind::Command => &[ModuleRole::Command],
            _ => &[],
        }
    }
}

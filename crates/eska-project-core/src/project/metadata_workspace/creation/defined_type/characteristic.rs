//! `Characteristic.<chart>` is the declared value domain, not `ChartOfCharacteristicTypesRef`.
use super::{
    BTreeSet, CFG, CORE, CreationReference, DefinedChoice, DefinedSpec, DefinedTypeProfile,
    IndependentResourceReferences220, MD, MetadataKind, Node, ObjectId, ProjectSession,
    PropertyKey, RecorderPeriod, ReferenceMember, TargetInput, accumulation, decimal_qualifiers,
    has_borrowed_identity, is_xs_member, one, plain_children, reference_descriptor,
    reference_identity, scalar, snapshot, variable_string_length,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Domain {
    ScalarPair,
    LargeReferences,
    LargeReferences114,
    BooleanReferences74,
    Mixed,
}

impl DefinedTypeProfile {
    fn characteristic_domain(self, domain: Domain) -> bool {
        match self {
            Self::IndependentPeriodicReferenceResource220(
                IndependentResourceReferences220::MonthAccount
                | IndependentResourceReferences220::QuarterAccount,
            ) => matches!(domain, Domain::ScalarPair | Domain::LargeReferences),
            Self::IndependentPeriodicReferenceResource220(
                IndependentResourceReferences220::Second(true),
            ) => matches!(
                domain,
                Domain::ScalarPair | Domain::LargeReferences | Domain::Mixed
            ),
            Self::DirectRegisterResource220(true) => matches!(
                domain,
                Domain::LargeReferences | Domain::LargeReferences114 | Domain::BooleanReferences74
            ),
            Self::DirectRegisterDimension220(true) => matches!(
                domain,
                Domain::LargeReferences | Domain::BooleanReferences74
            ),
            Self::RecorderDimension220(RecorderPeriod::Nonperiodical, true, true) => {
                domain == Domain::LargeReferences114
            }
            Self::RecorderDimension220(RecorderPeriod::RecorderPosition, true, true) => {
                matches!(domain, Domain::LargeReferences | Domain::LargeReferences114)
            }
            Self::DirectRecorderMonthDimension220 => domain == Domain::LargeReferences,
            Self::RecorderResource220(RecorderPeriod::RecorderPosition, true, true) => {
                domain == Domain::LargeReferences
            }
            Self::RecorderResource220(RecorderPeriod::Nonperiodical, true, true) => {
                domain == Domain::Mixed
            }
            _ => false,
        }
    }

    fn characteristic_enabled(self) -> bool {
        self.characteristic_domain(Domain::ScalarPair)
            || self.characteristic_domain(Domain::LargeReferences)
            || self.characteristic_domain(Domain::LargeReferences114)
            || self.characteristic_domain(Domain::BooleanReferences74)
            || self.characteristic_domain(Domain::Mixed)
    }
}

fn selected_domain(description: Node<'_, '_>) -> Option<(Domain, Vec<ReferenceMember>)> {
    if description
        .children()
        .filter(Node::is_element)
        .take(115)
        .count()
        > 114
    {
        return None;
    }
    let mut members = Vec::new();
    let mut unique = BTreeSet::new();
    let mut xs = BTreeSet::new();
    for node in description.children().filter(Node::is_element) {
        if !node.has_tag_name((CORE, "Type")) {
            continue;
        }
        if let Some((kind, name)) = reference_identity(node) {
            if !matches!(
                kind,
                MetadataKind::Catalog | MetadataKind::Document | MetadataKind::Enum
            ) || !unique.insert((kind, name.to_lowercase()))
            {
                return None;
            }
            members.push((kind, name.to_owned()));
            continue;
        }
        let primitive = ["string", "decimal", "boolean", "dateTime"]
            .into_iter()
            .find(|primitive| is_xs_member(node, primitive))?;
        if !xs.insert(primitive) {
            return None;
        }
    }
    let count = |kind| members.iter().filter(|(k, _)| *k == kind).count();
    let refs = (
        count(MetadataKind::Catalog),
        count(MetadataKind::Document),
        count(MetadataKind::Enum),
    );
    let string = || one(description, CORE, "StringQualifiers").and_then(variable_string_length);
    let decimal = |digits, fraction| {
        one(description, CORE, "NumberQualifiers")
            .is_some_and(|q| decimal_qualifiers(q, digits, fraction, &["Any"]))
    };
    let domain = match refs {
        (0, 0, 0)
            if xs == BTreeSet::from(["string", "decimal"])
                && plain_children(description, 4)
                && string() == Some(30)
                && decimal("10", "2") =>
        {
            Domain::ScalarPair
        }
        (43, 44, 26) if xs.is_empty() && plain_children(description, 113) => {
            Domain::LargeReferences
        }
        (35, 63, 16) if xs.is_empty() && plain_children(description, 114) => {
            Domain::LargeReferences114
        }
        (45, 0, 28) if xs == BTreeSet::from(["boolean"]) && plain_children(description, 74) => {
            Domain::BooleanReferences74
        }
        (6, 0, 3)
            if xs == BTreeSet::from(["string", "decimal", "boolean", "dateTime"])
                && plain_children(description, 16)
                && string() == Some(1024)
                && decimal("15", "3")
                && one(description, CORE, "DateQualifiers").is_some_and(|q| {
                    plain_children(q, 1)
                        && one(q, CORE, "DateFractions").and_then(scalar) == Some("Date")
                }) =>
        {
            Domain::Mixed
        }
        _ => return None,
    };
    Some((domain, members))
}

fn chart_domain(root: Node<'_, '_>, name: &str) -> Option<(Domain, Vec<ReferenceMember>)> {
    if root.attribute("version") != Some("2.20") {
        return None;
    }
    let item = one(root, MD, "ChartOfCharacteristicTypes")?;
    let props = one(item, MD, "Properties")?;
    if scalar(one(props, MD, "Name")?)? != name
        || has_borrowed_identity(props)
        || has_borrowed_identity(item)
    {
        return None;
    }
    let reference = accumulation::generated_ids(
        item,
        &format!("ChartOfCharacteristicTypesRef.{name}"),
        "Ref",
    )?;
    let domain =
        accumulation::generated_ids(item, &format!("Characteristic.{name}"), "Characteristic")?;
    if [reference[1], reference[2], domain[1], domain[2]]
        .into_iter()
        .map(str::to_ascii_lowercase)
        .collect::<BTreeSet<_>>()
        .len()
        != 4
    {
        return None;
    }
    selected_domain(one(props, MD, "Type")?)
}

fn checked_member(target: &TargetInput) -> Option<()> {
    let (kind, name) = &target.member;
    let doc = reference_descriptor(&target.input, &target.path, &target.id).ok()?;
    let root = doc.root_element();
    if root.attribute("version") != Some("2.20") {
        return None;
    }
    let item = one(root, MD, kind.designer_tag())?;
    let props = one(item, MD, "Properties")?;
    if scalar(one(props, MD, "Name")?)? != name
        || has_borrowed_identity(props)
        || has_borrowed_identity(item)
    {
        return None;
    }
    match kind {
        MetadataKind::Catalog | MetadataKind::Document => {
            accumulation::generated_ids(
                item,
                &format!("{}Ref.{name}", kind.designer_tag()),
                "Ref",
            )?;
        }
        MetadataKind::Enum => accumulation::enumeration(item, name)?,
        _ => return None,
    }
    Some(())
}

impl ProjectSession {
    fn characteristic_spec(&self, id: &ObjectId) -> Option<(Domain, DefinedSpec)> {
        let item = self.objects.get(id)?;
        if item.kind != MetadataKind::ChartOfCharacteristicTypes || item.parent.is_some() {
            return None;
        }
        let target = self.read_reference_target(item.kind, &item.name, None)?;
        let document = reference_descriptor(&target.input, &target.path, id).ok()?;
        let (domain, members) = chart_domain(document.root_element(), &item.name)?;
        Some((
            domain,
            DefinedSpec {
                reference: CreationReference {
                    object: id.clone(),
                    kind: item.kind,
                    name: item.name.clone(),
                    key: PropertyKey {
                        namespace: Some(CFG.to_owned()),
                        name: format!("Characteristic.{}", item.name),
                    },
                },
                path: target.path,
                snapshot: snapshot(&target.input),
                members,
            },
        ))
    }

    pub(super) fn characteristic_choice(
        &self,
        id: &ObjectId,
        profile: DefinedTypeProfile,
    ) -> Option<DefinedChoice> {
        let (domain, spec) = self.characteristic_spec(id)?;
        if !profile.characteristic_domain(domain) {
            return None;
        }
        let resolved = self.resolve_reference_targets(&spec.members, profile, |target, _| {
            checked_member(target)?;
            Some((target.path.clone(), snapshot(&target.input)))
        });
        if resolved.len() != spec.members.len() {
            return None;
        }
        Some(DefinedChoice {
            reference: spec.reference,
            path: spec.path,
            snapshot: spec.snapshot,
            targets: resolved
                .into_iter()
                .map(|((kind, name), target)| {
                    (ObjectId::from_parts(None, kind.as_str(), &name), target)
                })
                .collect(),
        })
    }

    pub(in crate::project::metadata_workspace::creation) fn extend_characteristic_choices(
        &self,
        mut destinations: Vec<(DefinedTypeProfile, &mut Vec<CreationReference>)>,
    ) {
        destinations.retain(|(profile, _)| profile.characteristic_enabled());
        let Some(&(first, _)) = destinations.first() else {
            return;
        };
        let specs: Vec<_> = self
            .objects
            .values()
            .filter(|object| object.kind == MetadataKind::ChartOfCharacteristicTypes)
            .filter_map(|object| self.characteristic_spec(&object.id))
            .filter(|(domain, _)| {
                destinations
                    .iter()
                    .any(|(profile, _)| profile.characteristic_domain(*domain))
            })
            .collect();
        let members: BTreeSet<_> = specs.iter().flat_map(|(_, spec)| &spec.members).collect();
        let valid =
            self.resolve_reference_targets(members, first, |target, _| checked_member(target));
        for (domain, spec) in specs {
            if spec.members.iter().all(|member| valid.contains_key(member)) {
                for (profile, references) in &mut destinations {
                    if profile.characteristic_domain(domain) {
                        references.push(spec.reference.clone());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn recorder_resources_require_the_native_domain_and_own_profile() {
    use DefinedTypeProfile as P;
    for (period, expected) in [
        (RecorderPeriod::RecorderPosition, Domain::LargeReferences),
        (RecorderPeriod::Nonperiodical, Domain::Mixed),
    ] {
        for own in [false, true] {
            for root in [false, true] {
                let profile = P::RecorderResource220(period, root, own);
                for domain in [
                    Domain::ScalarPair,
                    Domain::LargeReferences,
                    Domain::LargeReferences114,
                    Domain::BooleanReferences74,
                    Domain::Mixed,
                ] {
                    assert_eq!(
                        profile.characteristic_domain(domain),
                        root && own && domain == expected
                    );
                }
            }
        }
    }
    for period in [RecorderPeriod::Day, RecorderPeriod::Month] {
        let profile = P::RecorderResource220(period, true, true);
        assert!(!profile.characteristic_enabled());
    }
}

#[cfg(test)]
#[test]
fn independent_nonperiodical_characteristic_domains_require_exact_own_field_profiles() {
    use DefinedTypeProfile as P;
    for domain in [
        Domain::ScalarPair,
        Domain::LargeReferences,
        Domain::LargeReferences114,
        Domain::BooleanReferences74,
        Domain::Mixed,
    ] {
        assert_eq!(
            P::DirectRegisterResource220(true).characteristic_domain(domain),
            matches!(
                domain,
                Domain::LargeReferences | Domain::LargeReferences114 | Domain::BooleanReferences74
            )
        );
        assert_eq!(
            P::DirectRegisterDimension220(true).characteristic_domain(domain),
            matches!(
                domain,
                Domain::LargeReferences | Domain::BooleanReferences74
            )
        );
        for profile in [
            P::DirectRegisterResource220(false),
            P::DirectRegisterDimension220(false),
            P::DirectRegisterAttribute220,
            P::RegisterResource220,
            P::RegisterDimension220,
        ] {
            assert!(!profile.characteristic_domain(domain));
        }
    }
}

#[cfg(test)]
#[test]
fn recorder_dimension_characteristic_domains_match_native_composition() {
    use DefinedTypeProfile as P;
    for domain in [
        Domain::ScalarPair,
        Domain::LargeReferences,
        Domain::LargeReferences114,
        Domain::BooleanReferences74,
        Domain::Mixed,
    ] {
        for root in [false, true] {
            for own in [false, true] {
                assert_eq!(
                    P::RecorderDimension220(RecorderPeriod::Nonperiodical, root, own)
                        .characteristic_domain(domain),
                    root && own && domain == Domain::LargeReferences114
                );
                assert_eq!(
                    P::RecorderDimension220(RecorderPeriod::RecorderPosition, root, own)
                        .characteristic_domain(domain),
                    root && own
                        && matches!(domain, Domain::LargeReferences | Domain::LargeReferences114)
                );
                assert!(
                    !P::RecorderDimension220(RecorderPeriod::Day, root, own)
                        .characteristic_domain(domain)
                );
            }
        }
        assert_eq!(
            P::DirectRecorderMonthDimension220.characteristic_domain(domain),
            domain == Domain::LargeReferences
        );
        assert!(!P::DirectRecorderDimension220.characteristic_domain(domain));
        assert!(!P::DirectRecorderSecondDimension220.characteristic_domain(domain));
    }
}

use super::*;

impl Session {
    /// Link a relative `.cadio` or STEP file as a read-only definition of this document, and
    /// optionally place one occurrence of it.
    ///
    /// The file is read into this document's definitions; the definitions keep the identities the
    /// file states, namespaced by the link's own identity, so a reload finds them again. Nothing
    /// is written to the linked file: editing it is done in its own document.
    pub fn link_component(
        &mut self,
        registry: &Registry,
        params: &cadio_model::commands::LinkComponentParams,
    ) -> Result<LinkComponentOutput, String> {
        params.validate()?;
        let root = links::root_of(self);
        let project = links::project_root(self);
        let declared = cadio_model::SourcePath::parse(params.path.clone())
            .map_err(|error| error.to_string())?;
        let absolute =
            links::resolve(&root, &project, &declared).map_err(|error| error.to_string())?;
        let link_id = params
            .definition
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| links::stem_of(&declared));
        if self.document_feature(&link_id).is_some() {
            return Err(format!(
                "`{link_id}` already names a feature; choose an unused link definition"
            ));
        }
        let mut source = cadio_model::ExternalLink::new(declared.clone())
            .with_configuration(params.configuration.as_deref());
        let loaded = links::read_file(registry, &link_id, &mut source, &absolute, self)?;
        let mount = links::LinkPlacement::from_params(params);
        let placed = loaded.placed_parts(mount)?;
        if let Some(occupied) = loaded
            .definitions
            .iter()
            .map(|d| d.id.clone())
            .chain((0..placed.len()).map(|i| format!("{link_id}#{i}")))
            .find(|id| self.document_feature(id).is_some())
        {
            return Err(format!(
                "linking `{link_id}` would replace the existing feature `{occupied}`"
            ));
        }
        self.checkpoint();
        let (created, occurrences) =
            links::apply_loaded(self, &link_id, &source, &loaded, mount, &placed);
        let definitions: Vec<String> = loaded
            .definitions
            .iter()
            .map(|definition| definition.id.clone())
            .collect();
        self.invalidate_caches();
        Ok(LinkComponentOutput {
            definition: link_id,
            definitions,
            occurrences,
            created,
            source,
            parts: loaded.parts.len(),
        })
    }

    /// Reload every external link whose file's contents changed, and report what each one did.
    ///
    /// Apply all replacements together. A refusal must leave every definition
    /// and the undo history untouched, including other variants of the same file.
    pub fn reload_links(
        &mut self,
        registry: &Registry,
        only: Option<&str>,
    ) -> Result<LinkReloadReport, String> {
        let link_ids: Vec<String> = self
            .document
            .features
            .iter()
            .filter(|feature| {
                feature.recipe.as_ref().is_some_and(|recipe| {
                    recipe.command == cadio_model::commands::LINK_COMPONENT
                        && recipe.params.get("definition").is_some()
                })
            })
            .filter(|feature| only.is_none_or(|name| feature.id == name))
            .map(|feature| feature.id.clone())
            .collect();
        if let Some(name) = only
            && link_ids.is_empty()
        {
            return Err(format!("this document has no link `{name}` to reload"));
        }
        let root = links::root_of(self);
        let project = links::project_root(self);
        let mut reloaded = Vec::new();
        let mut unchanged = Vec::new();
        let mut pending = None;
        let mut failures = Vec::new();
        for link_id in &link_ids {
            let Some(feature) = self
                .document
                .features
                .iter()
                .find(|feature| feature.id == *link_id)
            else {
                continue;
            };
            let Some(mut link) = links::link_of(feature) else {
                continue;
            };
            let absolute = match links::resolve(&root, &project, &link.path) {
                Ok(absolute) => absolute,
                Err(error) => {
                    failures.push(LinkReloadFailure {
                        definition: link_id.clone(),
                        path: link.path.as_str().to_owned(),
                        reason: error.to_string(),
                    });
                    continue;
                }
            };
            // Only a STEP file is self-contained. A saved sub-assembly may have
            // different leaf placements or geometry even when its own bytes have not changed.
            if matches!(link.file_kind(), Ok(cadio_model::SourceFileKind::Step))
                && link.digest.is_some()
                && link.digest == links::file_digest(&absolute)
            {
                unchanged.push(link_id.clone());
                continue;
            }
            let mount = links::placement_of(feature);
            let (loaded, placed) = match links::read_file(
                registry, link_id, &mut link, &absolute, self,
            )
            .and_then(|loaded| {
                loaded.check_members(self, feature)?;
                let placed = loaded.placed_parts(mount)?;
                Ok((loaded, placed))
            }) {
                Ok(result) => result,
                Err(reason) => {
                    failures.push(LinkReloadFailure {
                        definition: link_id.clone(),
                        path: link.path.as_str().to_owned(),
                        reason,
                    });
                    continue;
                }
            };
            if loaded.unchanged(self, feature) {
                unchanged.push(link_id.clone());
                continue;
            }
            let staged = pending.get_or_insert_with(|| self.clone_document());
            let definitions_before = links::definition_faces(staged, link_id);
            links::apply_loaded(staged, link_id, &link, &loaded, mount, &placed);
            links::rebind_mates(staged, &definitions_before);
            reloaded.push(LinkReloaded {
                definition: link_id.clone(),
                path: link.path.as_str().to_owned(),
                digest: link.digest,
            });
        }
        if !failures.is_empty() {
            reloaded.clear();
        } else if let Some(staged) = pending {
            self.commit_assembly_edit(staged)?;
        }
        Ok(LinkReloadReport {
            reloaded,
            unchanged,
            failures,
            rebinds: self
                .brep_scope
                .rebinds()
                .iter()
                .map(|record| LinkRebind {
                    consumer: record.consumer_feature.clone(),
                    target: record.target_feature.clone(),
                    origin_id: record.origin_id,
                    resolved_ids: record.resolved_ids.clone(),
                    method: record.method.as_str().to_owned(),
                })
                .collect(),
        })
    }

    /// Imported reusable sub-assembly provenance descriptors recorded in this document.
    pub fn subassemblies(&self) -> &[cadio_model::SubassemblyRef] {
        &self.document.subassemblies
    }

    /// Import an external `.cadio` or `.step`/`.stp` sub-assembly as reusable hidden
    /// definition(s) plus placed `Occurrence`(s), persisting [`cadio_model::SubassemblyRef`].
    pub fn import_subassembly(
        &mut self,
        registry: &Registry,
        params: &cadio_model::commands::ImportSubassemblyParams,
    ) -> Result<SubassemblyImportOutput, String> {
        use std::sync::Arc;
        params.validate()?;
        let path_obj = std::path::Path::new(&params.path);
        let ext = path_obj
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();

        let fallback_name = path_obj
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("subassembly")
            .to_owned();
        let (parts, default_name, inputs, sub_mates) = match ext.as_str() {
            "cadio" => {
                let (input, bytes) = imports::Input::read(&params.path)?;
                let mut inputs = vec![input];
                let text = std::str::from_utf8(&bytes)
                    .map_err(|error| format!("{}: {error}", params.path))?;
                let doc = cadio_model::Document::parse(text)
                    .map_err(|error| format!("{}: {error}", params.path))?;
                if doc.units != self.unit() {
                    return Err(format!(
                        "{} is in {} and the document is in {}: importing sub-assembly across \
                         units is refused",
                        params.path,
                        doc.units.as_str(),
                        self.unit().as_str()
                    ));
                }
                let mut location = program::ReplayLocation::file(&params.path);
                location.pinned = self.location.pinned;
                let sub_session = program::replay_in_project(registry, &doc, location)
                    .map_err(|error| format!("{}: {error}", params.path))?;
                let promoted_mates = if params.flexible {
                    sub_session.mates().to_vec()
                } else {
                    Vec::new()
                };
                let model = links::document_parts(&sub_session, "")?;
                inputs.extend(model.inputs);
                let definitions: std::collections::BTreeMap<_, _> = model
                    .definitions
                    .into_iter()
                    .map(|d| (d.id, (d.name, d.body)))
                    .collect();
                let extracted = model
                    .parts
                    .into_iter()
                    .map(|part| {
                        let (name, body) = definitions.get(&part.definition).ok_or_else(|| {
                            format!(
                                "no evaluated body for sub-assembly definition `{}`",
                                part.definition
                            )
                        })?;
                        let member_id = part.member.first().cloned();
                        Ok((
                            part.definition,
                            name.clone(),
                            body.clone(),
                            part.placement,
                            part.quantity,
                            part.parents,
                            member_id,
                        ))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let doc_name = if doc.name.trim().is_empty() || doc.name == "Untitled document" {
                    fallback_name
                } else {
                    doc.name
                };
                (extracted, doc_name, inputs, promoted_mates)
            }
            "step" | "stp" => {
                let (input, bytes) = imports::Input::read(&params.path)?;
                let (assembly, report) = cadio_exchange::step::parse_assembly_with_report(
                    &String::from_utf8_lossy(&bytes),
                )
                .map_err(|error| format!("{}: {error}", params.path))?;
                if !report.diagnostic.closed {
                    return Err(format!(
                        "{} rebuilds an assembly body that is not closed: {}",
                        params.path,
                        report.diagnostic.warnings.join("; ")
                    ));
                }
                if assembly.unit != self.unit() {
                    return Err(format!(
                        "{} is in {} and the document is in {}: importing across units needs a \
                         conversion this reader does not have",
                        params.path,
                        assembly.unit.as_str(),
                        self.unit().as_str()
                    ));
                }
                let default_name = report
                    .part_name
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(fallback_name);
                let extracted = assembly
                    .instances
                    .into_iter()
                    .map(|i| {
                        (
                            i.product_id,
                            i.name,
                            Arc::new(i.body),
                            i.placement,
                            1,
                            i.parents,
                            None,
                        )
                    })
                    .collect();
                (extracted, default_name, vec![input], Vec::new())
            }
            other => {
                return Err(format!(
                    "`{}` has unsupported sub-assembly extension `{other}`; expected .cadio, .step, or .stp",
                    params.path
                ));
            }
        };

        if parts.is_empty() {
            return Err(format!("{} contains no placed solid parts", params.path));
        }
        let count = parts
            .iter()
            .try_fold(0usize, |n, (_, _, _, _, q, _, _)| {
                usize::try_from(*q).ok().and_then(|q| n.checked_add(q))
            })
            .ok_or("sub-assembly occurrence count exceeds the supported range")?;
        let sub_name = params
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or(default_name);
        let parent_place = params.placement();

        let mut definitions: std::collections::BTreeMap<_, _> = self
            .document
            .features
            .iter()
            .filter_map(|f| {
                let recipe = f.recipe.as_ref()?;
                if recipe.command != cadio_model::commands::IMPORT_SUBASSEMBLY
                    || recipe.params.get("path")?.as_str()? != params.path
                {
                    return None;
                }
                Some((
                    recipe.params.get("source_id")?.as_str()?.to_owned(),
                    f.id.clone(),
                ))
            })
            .collect();
        self.checkpoint();
        let mut created = Vec::new();
        let mut def_entries = Vec::new();
        let scope = format!("import:{}", self.document.next_feature);
        let inputs: Arc<[imports::Input]> = inputs.into();
        for (source, name, body, placement, quantity, mut parents, member_id) in parts {
            links::mount(&mut parents, parent_place, &scope);
            let id = definitions.entry(source.clone()).or_insert_with(|| {
                let id = self.imported_definition(
                    cadio_model::commands::IMPORT_SUBASSEMBLY,
                    &params.path,
                    &source,
                    name,
                    Arc::unwrap_or_clone(body),
                    inputs.clone(),
                );
                created.push(id.clone());
                id
            });
            def_entries.push((id.clone(), placement, quantity, parents, member_id));
        }
        let mut leaf_ids = std::collections::BTreeSet::new();
        let mut occurrences = Vec::with_capacity(def_entries.len());
        let mut sub_member_to_occ = std::collections::BTreeMap::new();
        let mut total = mass::VolumeTotal::default();
        for (def_id, local, quantity, parents, member_id) in &def_entries {
            leaf_ids.insert(def_id.clone());
            let composed = compose_occurrence_placements(parent_place, *local);
            let placed = self
                .occurrence_inner_opts(
                    def_id,
                    composed,
                    *quantity,
                    None,
                    false,
                    parents,
                    false,
                    params.flexible,
                )?
                .clone();
            if let Some(member) = member_id {
                sub_member_to_occ.insert(member.clone(), placed.id.clone());
            }
            total.add(self, &placed, *quantity);
            occurrences.push(placed.id.clone());
            created.push(placed.id);
        }

        if params.flexible && !sub_mates.is_empty() {
            for mate in sub_mates {
                if let (Some(parent_occ), Some(child_occ)) = (
                    sub_member_to_occ.get(&mate.parent.entity),
                    sub_member_to_occ.get(&mate.child.entity),
                ) {
                    let mut promoted = mate;
                    promoted.id = format!("{scope}/{}", promoted.id);
                    promoted.parent.entity = parent_occ.clone();
                    promoted.child.entity = child_occ.clone();
                    self.document.mates.push(promoted);
                }
            }
            self.resolve_mates();
        }

        let mut sub_ref =
            cadio_model::SubassemblyRef::new(sub_name, &params.path, count, self.unit().as_str())?;
        sub_ref.flexible = params.flexible;
        self.document.subassemblies.push(sub_ref.clone());
        self.invalidate_caches();

        Ok(SubassemblyImportOutput {
            definitions: leaf_ids.into_iter().collect(),
            occurrences,
            created,
            subassembly: sub_ref,
            volume: total.value(),
            mass_unavailable: total.unavailable,
        })
    }
}
/// Output returned by [`Session::import_subassembly`].
#[derive(Clone, Debug, PartialEq)]
pub struct SubassemblyImportOutput {
    pub definitions: Vec<String>,
    pub occurrences: Vec<String>,
    pub created: Vec<String>,
    pub subassembly: cadio_model::SubassemblyRef,
    pub volume: Option<f64>,
    pub mass_unavailable: std::collections::BTreeMap<String, String>,
}

/// What `doc.link_component` created: the link's own definition, the definitions it imported, and
/// the occurrences it placed.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkComponentOutput {
    pub definition: String,
    pub definitions: Vec<String>,
    pub occurrences: Vec<String>,
    pub created: Vec<String>,
    pub source: cadio_model::ExternalLink,
    /// How many placements the linked file itself states.
    pub parts: usize,
}

/// One link a reload refreshed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkReloaded {
    pub definition: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}

/// One link a reload refused, and why. The link keeps the definitions it had.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkReloadFailure {
    pub definition: String,
    pub path: String,
    pub reason: String,
}

/// One entity a reload re-attached after the upstream geometry changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkRebind {
    pub consumer: String,
    pub target: String,
    pub origin_id: u64,
    pub resolved_ids: Vec<u64>,
    pub method: String,
}

/// The result of `doc.reload_links`: what was refreshed, what was already current, what refused,
/// and every entity re-attachment the reload recorded.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkReloadReport {
    pub reloaded: Vec<LinkReloaded>,
    pub unchanged: Vec<String>,
    pub failures: Vec<LinkReloadFailure>,
    pub rebinds: Vec<LinkRebind>,
}

impl LinkReloadReport {
    /// Whether every link asked of this reload was refreshed or already current.
    pub fn is_clean(&self) -> bool {
        self.failures.is_empty()
    }
}

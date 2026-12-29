//! Exchange one verified group on a new NEF/sidecar pair.
//! Preserve the original byte stream outside the corresponding value.
use super::*;
use std::{fs, io::Write, path::PathBuf};

const SDC: &str = "http://ns.nikon.com/sdc/1.0/";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SidecarVariant {
    Windows111,
    Mac110,
}

impl SidecarVariant {
    pub(super) fn newline(self) -> &'static str {
        match self {
            Self::Windows111 => "\r\n",
            Self::Mac110 => "\n",
        }
    }

    pub(super) fn app_version(self) -> &'static str {
        match self {
            Self::Windows111 => "1.11 W",
            Self::Mac110 => "1.10 M",
        }
    }
}

pub(super) fn verified_container<'a, 'input>(
    doc: &'a Document<'input>,
    xml: &str,
) -> Result<(Node<'a, 'input>, SidecarVariant)> {
    let find = |ns: &str, tag: &str| -> Result<Node<'_, '_>> {
        unique(doc.descendants().filter(|n| n.has_tag_name((ns, tag))))?
            .ok_or_else(|| "missing sidecar field".into())
    };
    let edits = find(NINE, "NineEdits")?;
    let container = edits.parent_element().ok_or("missing edit container")?;
    if !container.has_tag_name((RDF, "Description"))
        || edits.children().count() != 1
        || !xml.trim_end().ends_with("<?xpacket end=\"w\"?>")
    {
        return Err("unexpected or read-only packet".into());
    }
    for (ns, key, value) in [
        (SDC, "about", "nikon sidecar/1.0"),
        (SDC, "version", "1.1.0"),
        (SDC, "appname", "NX Studio"),
        (NINE, "version", "2.0.0"),
    ] {
        let n = find(ns, key)?;
        if n.parent_element() != Some(container)
            || n.children().count() != 1
            || n.text() != Some(value)
        {
            return Err("unknown NX Studio version or structure".into());
        }
    }
    let version = find(SDC, "appversion")?;
    if version.parent_element() != Some(container) || version.children().count() != 1 {
        return Err("unknown NX Studio version or structure".into());
    }
    let variant = match version.text() {
        Some("1.11 W") => SidecarVariant::Windows111,
        Some("1.10 M") if !xml.contains('\r') => SidecarVariant::Mac110,
        _ => return Err("unknown NX Studio version or structure".into()),
    };
    Ok((container, variant))
}
impl Snapshot {
    pub(super) fn exposure_packet(&self, ev: f32) -> Result<String> {
        if !(-5.0..=5.0).contains(&ev) || (ev * 100. - (ev * 100.).round()).abs() > 0.0001 {
            return Err("exposure must be -5 to +5 in hundredths".into());
        }
        let old = self
            .fields
            .exposure_ev
            .filter(|v| (-5.0..=5.0).contains(v))
            .ok_or("no active gain")?;
        let doc = Document::parse(&self.xml)?;
        let (container, _) = verified_container(&doc, &self.xml)?;
        let edits = unique(
            container
                .children()
                .filter(|n| n.has_tag_name((NINE, "NineEdits"))),
        )?
        .ok_or("missing edits")?;
        let inner = edits.text().ok_or("missing edits")?;
        let nested = Document::parse(inner)?;
        let gain = unique(nested.descendants().filter(|n| n.has_tag_name("Gain")))?
            .ok_or("missing gain")?;
        if gain.children().count() != 1
            || gain.attributes().len() != 0
            || !gain.first_child().is_some_and(|n| n.is_text())
        {
            return Err("unsupported gain element".into());
        }
        let raw = gain.text().ok_or("empty gain")?;
        if raw.parse::<f32>()? != old
            || !raw
                .bytes()
                .all(|b| b.is_ascii_digit() || b"-+.".contains(&b))
        {
            return Err("unsupported gain representation".into());
        }
        let body = edits.first_child().ok_or("no text")?.range();
        let encoded = &self.xml[body.clone()];
        let prefix = "&lt;Gain&gt;";
        let expected = format!("{prefix}{raw}&lt;/Gain&gt;");
        let mut hits = encoded.match_indices(&expected);
        let offset = hits.next().ok_or("unsupported gain encoding")?.0;
        if hits.next().is_some() {
            return Err("ambiguous gain encoding".into());
        }
        let start = body.start + offset + prefix.len();
        let mut xml = self.xml.clone();
        xml.replace_range(start..start + raw.len(), &format!("{ev:.2}"));
        if xml.len() as u64 > LIMIT || parse(&xml)?.exposure_ev != Some(ev) {
            return Err("exposure verification failed".into());
        }
        Ok(xml)
    }

    /// The destination must not exist. Publish the photo last so a browser
    /// never sees a half-copied RAW or a new RAW without its record.
    pub fn copy_with_exposure(&self, photo: &Path, ev: f32, destination: &Path) -> Result<PathBuf> {
        self.copy_pair(photo, self.exposure_packet(ev)?, destination)
    }
    pub fn copy_with_marks(
        &self,
        photo: &Path,
        value: super::Marks,
        destination: &Path,
    ) -> Result<PathBuf> {
        let xml = match self.selection_packet(photo)? {
            (_, Some(camera)) => camera.write(&self.xml, value)?,
            (_, None) => self.with_marks(value)?,
        };
        self.copy_pair(photo, xml, destination)
    }
    pub fn copy_with_curves(
        &self,
        photo: &Path,
        local: &Edits,
        destination: &Path,
    ) -> Result<PathBuf> {
        if crate::photo::read(photo)?.model.trim() != "NIKON Z 30" {
            return Err("仅支持已验证的 Z30 NEF 及对应旁文件".into());
        }
        let xml = self.with_curves(CurveSet::from_edits(local)?)?;
        self.copy_pair(photo, xml, destination)
    }
    fn copy_pair(&self, photo: &Path, xml: String, destination: &Path) -> Result<PathBuf> {
        if !photo
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("nef"))
            || sidecar_for(photo).as_ref() != Some(&self.path)
            || !fs::symlink_metadata(photo)?.is_file()
            || !fs::symlink_metadata(&self.path)?.is_file()
        {
            return Err("expected a matched NEF and sidecar".into());
        }
        let name = photo.file_name().ok_or("no NEF name")?;
        self.check_current()?;
        let mut source = File::open(photo)?;
        let before = source.metadata()?;
        fs::create_dir(destination)?;
        let target = destination.join(name);
        let record = sidecar_for(&target).ok_or("no sidecar filename")?;
        let mut raw = tempfile::NamedTempFile::new_in(destination)?;
        let size = std::io::copy(&mut source, &mut raw)?;
        raw.as_file().sync_all()?;
        if size != before.len()
            || size == 0
            || fs::metadata(photo)?.modified()? != before.modified()?
        {
            return Err("source changed during copy".into());
        }
        let parent = record.parent().ok_or("no record destination")?;
        fs::create_dir(parent)?;
        let mut out = tempfile::NamedTempFile::new_in(parent)?;
        out.write_all(xml.as_bytes())?;
        out.as_file().sync_all()?;
        self.check_current()?;
        out.persist_noclobber(&record)?;
        if packet(&record)? != xml {
            return Err("copy verification failed".into());
        }
        raw.persist_noclobber(&target)?;
        Ok(target)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    pub(crate) fn sample() -> String {
        format!(r#"<rdf:Description xmlns:rdf="{RDF}" xmlns:s="{SDC}" xmlns:e="{NINE}">
<s:about>nikon sidecar/1.0</s:about><s:version>1.1.0</s:version><s:appname>NX Studio</s:appname><s:appversion>1.11 W</s:appversion>
<e:version>2.0.0</e:version><unknown>保留 &amp; 123</unknown>
<e:NineEdits>&lt;userData&gt;&lt;filter id="nikon::ExposureSettings"&gt;&lt;active&gt;true&lt;/active&gt;&lt;parameters&gt;&lt;ApplyGain&gt;true&lt;/ApplyGain&gt;&lt;Gain&gt;1&lt;/Gain&gt;&lt;/parameters&gt;&lt;/filter&gt;&lt;/userData&gt;</e:NineEdits>
</rdf:Description>
<?xpacket end="w"?>"#).replace('\n',"\r\n")
    }
    pub(crate) fn sample_mac() -> String {
        sample().replace("1.11 W", "1.10 M").replace("\r\n", "\n")
    }
    pub(crate) fn snapshot(xml: String) -> Snapshot {
        Snapshot {
            path: PathBuf::new(),
            fields: parse(&xml).unwrap(),
            xml,
        }
    }
    #[test]
    fn replacement_is_byte_exact_and_limited_to_known_writable_gain() {
        for (original, bad_versions) in [
            (sample(), vec![("1.11 W", "1.12 W"), ("1.11 W", "1.10 W")]),
            (
                sample_mac(),
                vec![("1.10 M", "1.11 M"), ("1.10 M", "1.10 W"), ("\n", "\r\n")],
            ),
        ] {
            let s = snapshot(original.clone());
            for v in [-5., -0.25, 0., 0.5, 1.23, 5.] {
                assert_eq!(
                    s.exposure_packet(v).unwrap(),
                    original.replace("Gain&gt;1&lt;", &format!("Gain&gt;{v:.2}&lt;"))
                );
            }
            for v in [-5.01, 5.01, 0.001, f32::NAN] {
                assert!(s.exposure_packet(v).is_err())
            }
            for (a, b) in bad_versions.into_iter().chain([
                ("end=\"w\"", "end=\"r\""),
                ("true", "false"),
                (
                    "&lt;/userData&gt;",
                    "&lt;Gain&gt;7&lt;/Gain&gt;&lt;/userData&gt;",
                ),
                ("&lt;Gain&gt;", "&lt;Gain foo='a'&gt;"),
            ]) {
                assert!(
                    snapshot(original.replace(a, b))
                        .exposure_packet(0.5)
                        .is_err()
                )
            }
        }
    }
    #[test]
    fn exchange_copy_rejects_changed_source_and_existing_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let photo = tmp.path().join("同名.NEF");
        let p = sidecar_for(&photo).unwrap();
        fs::create_dir(p.parent().unwrap()).unwrap();
        fs::write(&photo, b"test photo").unwrap();
        fs::write(&p, sample()).unwrap();
        let s = Snapshot::open(&p).unwrap();
        let dir = tmp.path().join("copy");
        let copy = s.copy_with_exposure(&photo, 0.5, &dir).unwrap();
        assert_eq!(fs::read(copy.clone()).unwrap(), b"test photo");
        assert_eq!(
            read(&sidecar_for(&copy).unwrap()).unwrap().exposure_ev,
            Some(0.5)
        );
        assert_eq!(packet(&p).unwrap(), sample());
        assert!(s.copy_with_exposure(&photo, 0.25, &dir).is_err());
        fs::write(&p, format!("{} ", sample())).unwrap();
        assert!(
            s.copy_with_exposure(&photo, 0.5, &tmp.path().join("stale"))
                .is_err()
        );
        assert!(!tmp.path().join("stale").exists());
    }
}

//! Repeat just the source visual, retaining visual origins, colours and
//! textures. Preserve all other subtrees, including mimic, collision and inertia.
use super::{
    super::{referenced_files, urdf_package::AssetStore},
    Part,
};
use std::{collections::HashMap, fs, path::Path};
use xml::{
    attribute::OwnedAttribute, name::OwnedName, reader::XmlEvent as Event, EventReader, EventWriter,
};

pub(super) fn write(source: &Path, dest: &Path, parts: &[Part]) -> Result<(), String> {
    let uris: HashMap<_, _> = referenced_files(source)
        .map_err(|e| e.to_string())?
        .into_iter()
        .collect();
    let mut assets = AssetStore::default();
    let raw = fs::read_to_string(source).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    let mut writer = EventWriter::new(&mut buf);
    let mut visual = Vec::new();
    let mut visual_no = 0;
    let mut index = 0;
    for event in EventReader::from_str(&raw) {
        let mut event = event.map_err(|e| e.to_string())?;
        if let Event::StartElement {
            name, attributes, ..
        } = &mut event
        {
            if name.local_name == "texture" || (name.local_name == "mesh" && visual.is_empty()) {
                if let Some(a) = attributes
                    .iter_mut()
                    .find(|a| a.name.local_name == "filename")
                {
                    let file = uris.get(&a.value).ok_or("Unresolved URDF asset")?;
                    a.value = assets.reference(file, &a.value, dest)?;
                }
            }
        }
        if visual.is_empty()
            && !matches!(&event,Event::StartElement{name,..} if name.local_name=="visual")
        {
            if let Some(e) = event.as_writer_event() {
                writer.write(e).map_err(|e| e.to_string())?;
            }
            continue;
        }
        let end = matches!(&event,Event::EndElement{name} if name.local_name=="visual");
        visual.push(event);
        if !end {
            continue;
        }
        visual_no += 1;
        let start = index;
        while let Some(part) = parts.get(index).filter(|p| p.visual_no == visual_no) {
            index += 1;
            for mut item in visual.iter().cloned() {
                match &mut item {
                    Event::StartElement {
                        name, attributes, ..
                    } if name.local_name == "visual" => {
                        attributes.retain(|a| a.name.local_name != "name");
                        attributes.push(OwnedAttribute::new(
                            OwnedName::local("name"),
                            format!("recovered_{index:05}"),
                        ));
                    }
                    Event::StartElement {
                        name, attributes, ..
                    } if is_shape(&name.local_name) => {
                        name.local_name = "mesh".into();
                        *attributes = vec![
                            OwnedAttribute::new(OwnedName::local("filename"), &part.file),
                            OwnedAttribute::new(OwnedName::local("scale"), "0.001 0.001 0.001"),
                        ];
                    }
                    Event::EndElement { name } if is_shape(&name.local_name) => {
                        name.local_name = "mesh".into()
                    }
                    _ => (),
                }
                if let Some(e) = item.as_writer_event() {
                    writer.write(e).map_err(|e| e.to_string())?;
                }
            }
        }
        if start == index {
            return Err("Unexpected URDF visual".into());
        }
        visual.clear();
    }
    if index != parts.len() || !visual.is_empty() {
        return Err("URDF visual count changed".into());
    }
    drop(writer);
    fs::write(dest.join(super::ROBOT), buf).map_err(|e| e.to_string())
}
fn is_shape(name: &str) -> bool {
    matches!(name, "mesh" | "box" | "sphere" | "cylinder")
}

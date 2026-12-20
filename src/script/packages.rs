//! Package bodies remain inactive until a game script requests activation.
//! Link programs after a mode change to keep the current simulation isolated.
use super::{
    lex,
    load::body_end,
    runtime::{Fields, Native, Program, Val},
    Definitions,
};
use std::collections::BTreeMap;

type Functions = BTreeMap<String, Vec<String>>;
#[derive(Default)]
pub(super) struct Packages {
    declarations: BTreeMap<String, Functions>,
    active: Vec<String>,
    pub parents: BTreeMap<String, String>,
}

impl Packages {
    pub fn collect(&mut self, source: &str) -> Result<(), String> {
        let tokens = lex(source)?;
        let mut t = &tokens[..];
        while !t.is_empty() {
            if t.len() >= 3 && t[0].eq_ignore_ascii_case("package") && t[2] == "{" {
                let end = 2 + body_end(&t[2..])?;
                let name = t[1].to_ascii_lowercase();
                let mut body = &t[3..end];
                let mut entries = Functions::new();
                while !body.is_empty() {
                    if body[0] == ";" {
                        body = &body[1..];
                        continue;
                    }
                    if body.len() < 4 || !body[0].eq_ignore_ascii_case("function") || body[2] != "("
                    {
                        return Err(format!("unexpected statement in package {name}"));
                    }
                    let start = body
                        .iter()
                        .position(|s| *s == "{")
                        .ok_or("missing package function")?;
                    let after = start + body_end(&body[start..])? + 1;
                    let key = body[1].to_ascii_lowercase();
                    if entries
                        .insert(key, body[2..after].iter().map(|v| v.to_string()).collect())
                        .is_some()
                    {
                        return Err(format!("duplicate {} in package {name}", body[1]));
                    }
                    body = &body[after..];
                }
                if self.declarations.insert(name.clone(), entries).is_some() {
                    return Err(format!("duplicate package {name}"));
                }
                t = &t[end + 1..];
            } else if t[0] == "{" {
                t = &t[body_end(t)? + 1..];
            } else {
                t = &t[1..];
            }
        }
        Ok(())
    }
}

struct Selection<'a> {
    packages: &'a Packages,
    active: Vec<String>,
}
impl Native for Selection<'_> {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        if self.packages.declarations.contains_key(name) {
            Ok(Val::Text(name.into()))
        } else {
            Err(format!("unknown package {name}"))
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        let (None, [value]) = (id, args) else {
            return Err(format!("invalid package call {name}"));
        };
        let key = value.text()?.to_ascii_lowercase();
        let known = self.packages.declarations.contains_key(&key);
        match name {
            "ispackage" => return Ok(Val::Num(u8::from(known) as f32)),
            "activatepackage" if known => {
                if !self.active.contains(&key) {
                    self.active.push(key);
                }
            }
            "deactivatepackage" => {
                if let Some(i) = self.active.iter().position(|x| x == &key) {
                    self.active.truncate(i);
                }
            }
            _ => return Err(format!("unsupported package call {name}({key})")),
        }
        Ok(Val::Empty)
    }
}

impl Definitions {
    pub(super) fn select_packages(&mut self, mode: &str, callback: &str) -> Result<(), String> {
        let mut fields = Fields::default();
        fields.put(1, "class", Val::Text(mode.into()));
        let mut host = Selection {
            packages: &self.packages,
            active: self.packages.active.clone(),
        };
        Program::load(self, callback)?.run(&mut host, &mut fields, &[Val::Object(1)])?;
        let active = host.active;
        for package in &active {
            for key in self.packages.declarations[package].keys() {
                if self.ambiguous.contains(key) {
                    return Err(format!("ambiguous package base {key}"));
                }
            }
        }
        // Restore the original functions, then rebuild the override stack. Hidden
        // keys preserve the lexical Parent:: target of each displaced function.
        let packages = &mut self.packages;
        while let Some(name) = packages.active.pop() {
            for key in packages.declarations[&name].keys() {
                self.functions.remove(key);
                if let Some(prev) = packages.parents.remove(key) {
                    let old = self.functions.remove(&prev).unwrap();
                    self.functions.insert(key.clone(), old);
                    if let Some(parent) = packages.parents.remove(&prev) {
                        packages.parents.insert(key.clone(), parent);
                    }
                }
            }
        }
        for name in active {
            for (key, body) in &packages.declarations[&name] {
                if let Some(old) = self.functions.insert(key.clone(), body.clone()) {
                    let prev = format!("@{name}/{key}");
                    self.functions.insert(prev.clone(), old);
                    if let Some(parent) = packages.parents.insert(key.clone(), prev.clone()) {
                        packages.parents.insert(prev, parent);
                    }
                }
            }
            packages.active.push(name);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stacked_packages_restore_displaced_methods_and_globals() {
        let mut defs = Definitions::default();
        let s = r#"
          function start(%g){activatePackage(First);if(isPackage(Second)) activatePackage(Second);}
          function removeTop(%g){deactivatePackage(Second);}
          function stop(%g){deactivatePackage(First);}
          function Unit::points(%u){return 2;}
          function bonus(){return 1;}
          function score(%u){return %u.points()+bonus();}
          package First {
              function Unit::points(%u){return Parent::points(%u)*3;}
              function bonus(){return Parent::bonus()+4;}
          };
          package Second {
              function Unit::points(%u){return Parent::points(%u)+10;}
              function bonus(){return Parent::bonus()*2;}
          };
        "#;
        defs.callbacks(s).unwrap();
        defs.packages.collect(s).unwrap();
        for (cb, expected) in [
            ("", 3.),
            ("start", 26.),
            ("removeTop", 11.),
            ("start", 26.),
            ("stop", 3.),
        ] {
            if !cb.is_empty() {
                defs.select_packages("First", cb).unwrap();
            }
            let code = Program::objects(&defs, "score", &[("", 1, "Unit")]).unwrap();
            assert_eq!(
                code.run(&mut (), &mut Fields::default(), &[Val::Object(1)])
                    .unwrap(),
                Some(Val::Num(expected))
            );
        }
    }
}

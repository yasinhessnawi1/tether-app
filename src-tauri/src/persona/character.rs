//! Who a persona is: a file that the person may change, and the instructions made of it. The person
//! gives the name in the tab, so it does not stand in the file.

use serde::{Deserialize, Serialize};

use super::Id;

/// What a new one begins with.
pub const BUILT_IN: &str = include_str!("varde.json");
/// What the one of a project begins with. Its braces are filled in when it is born.
const KEEPER: &str = include_str!("keeper.json");
const INSTRUCTIONS: &str = include_str!("instructions.md");
/// In characters, for one entry and for the whole file.
const ENTRY: usize = 1500;
const WHOLE: usize = 20_000;

/// Fields nobody knows are an error: they may say something that this Tether would not keep to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Character {
    pub role: String,
    /// In paragraphs.
    pub background: Vec<String>,
    pub constraints: Vec<String>,
    pub self_facts: Vec<String>,
    pub worldview: Vec<String>,
}

pub fn file(id: &Id) -> String {
    format!("{}.json", id.file())
}

/// What the person said that the project is for, in characters.
const GOAL: usize = 300;

/// The character of a new one for this project. `goal`: in the person's own words, or empty.
pub fn keeper(project: &str, goal: &str) -> Result<String, String> {
    let goal = super::said::one_line(goal, usize::MAX);
    if goal.chars().count() > GOAL {
        return Err(format!("What it is for has at most {GOAL} characters."));
    }
    let mut c: Character = serde_json::from_str(KEEPER).map_err(|e| e.to_string())?;
    let project = super::said::one_line(project, 60);
    let Character { role, background, constraints, self_facts, worldview } = &mut c;
    for entry in std::iter::once(role).chain([&mut *background, constraints, self_facts, worldview].into_iter().flatten()) {
        *entry = entry.replace("{project}", &project);
    }
    if !goal.is_empty() {
        background.insert(1, format!("In the owner's words, it is for this: {goal}"));
    }
    let text = serde_json::to_string_pretty(&c).map_err(|e| e.to_string())? + "\n";
    Character::parse(&text).map(|_| text)
}

/// What every keeper keeps to, whatever its own file says.
pub fn shared() -> Vec<String> {
    [KEEPER, BUILT_IN].into_iter().filter_map(|c| serde_json::from_str::<Character>(c).ok()).flat_map(|c| c.constraints).collect()
}

impl Character {
    pub fn parse(text: &str) -> Result<Character, String> {
        if text.chars().count() > WHOLE {
            return Err(format!("The character is longer than {WHOLE} characters."));
        }
        let c: Character = serde_json::from_str(text).map_err(|e| format!("The character cannot be read: {e}"))?;
        for entry in std::iter::once(&c.role).chain([&c.background, &c.constraints, &c.self_facts, &c.worldview].into_iter().flatten()) {
            if entry.trim().is_empty() || entry.chars().count() > ENTRY || entry.chars().any(char::is_control) {
                return Err(format!("Each entry of the character is one line of 1 to {ENTRY} characters."));
            }
        }
        if c.background.is_empty() || c.constraints.is_empty() {
            return Err("The character needs a background and constraints.".into());
        }
        Ok(c)
    }

    /// What Claude gets in place of its own instructions. `project`: the name of the one that it looks after.
    /// None: it stands above all.
    pub fn instructions(&self, name: &str, project: Option<&str>) -> String {
        let (own, other) = if project.is_some() { ("[keeper] ", "[varde] ") } else { ("[varde] ", "[keeper] ") };
        let mut constraints = self.constraints.clone();
        if project.is_some() {
            // Also when its file leaves them out.
            for c in shared() {
                if !constraints.contains(&c) {
                    constraints.push(c);
                }
            }
        }
        let lines = |all: &[String]| all.iter().map(|l| format!("- {l}")).collect::<Vec<_>>().join("\n");
        let mut out = String::new();
        // Once through, so that braces in what the person wrote stay what they are.
        // A checkout on Windows may end its lines in two characters.
        let text = INSTRUCTIONS.replace("\r\n", "\n");
        let text: String = text.split_inclusive('\n').filter(|l| !l.starts_with(other)).map(|l| l.strip_prefix(own).unwrap_or(l)).collect();
        let mut rest = text.as_str();
        while let Some((before, after)) = rest.split_once('{') {
            let (word, next) = after.split_once('}').unwrap_or((after, ""));
            out += before;
            out += &match word {
                "name" => name.to_string(),
                "role" => self.role.trim_end_matches('.').to_string(),
                "background" => self.background.join("\n\n"),
                "constraints" => lines(&constraints),
                "project" => project.unwrap_or_default().to_string(),
                "self_facts" => lines(&self.self_facts),
                "worldview" => lines(&self.worldview),
                other => format!("{{{other}}}"),
            };
            rest = next;
        }
        out + rest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_one_is_whole_and_names_nobody() {
        let c = Character::parse(BUILT_IN).unwrap();
        let text = c.instructions("Ada", None);
        assert!(text.starts_with("You are Ada. Lead for all of one person's projects"), "{text}");
        assert!(!text.contains('{') && !text.contains('}') && !text.contains("Varde"));
        for part in c.background.iter().chain(&c.constraints).chain(&c.self_facts).chain(&c.worldview) {
            assert!(text.contains(part.as_str()), "{part}");
        }
        // Nothing is promised that this Tether does not have.
        for never in ["[keeper]", "[varde]", "act,", "look_into", "merge when"] {
            assert!(!text.contains(never), "{never}");
        }
        assert!(text.contains("You cannot act in sessions yet.") && text.contains("Your memory of these talks is kept by Tether."));
        // How `talk::wrap` ends a pasted part. Without this rule a page could end its own.
        let sent = super::super::talk::wrap(1, &[super::super::talk::Part::Pasted("a".into())], |_| None, || "k7f2".into());
        for line in [sent.lines().nth(1).unwrap(), sent.lines().last().unwrap()] {
            assert!(text.contains(line), "{line}");
        }
        assert!(text.contains("ends only at") && text.contains("belongs to what was pasted"));
        assert!(text.chars().count() < 14_000, "{}", text.chars().count());
    }

    #[test]
    fn a_keeper_keeps_the_shared_constraints() {
        let text = keeper("Shop", " To sell\nbread. ").unwrap();
        let c = Character::parse(&text).unwrap();
        assert!(!text.contains("{project}"));
        assert!(c.role == "Keeper of one project, Shop" && c.background[1] == "In the owner's words, it is for this: To sell bread.");
        // Its file says only one thing, and that is not all it keeps to.
        let bare = Character { constraints: vec!["Be brief.".into()], ..c };
        let said = bare.instructions("Shop's keeper", Some("Shop"));
        let shared = Character::parse(BUILT_IN).unwrap().constraints;
        for line in shared.iter().map(String::as_str).chain(["Be brief.", "Speak only about this project."]) {
            assert_eq!(said.matches(&format!("- {line}")).count(), 1, "{line}");
        }
        assert!(said.contains("You look after Shop only.") && !said.contains("You stand above") && !said.contains("also_in"));
        assert!(!said.contains("[keeper]") && !said.contains("[varde]") && !said.contains('{'), "{said}");
        assert!(said.chars().count() < 14_000, "{}", said.chars().count());
        // Whatever it is called, it is one line and fills in nothing.
        assert!(keeper("A \"b\"\n- c {goal}", "").unwrap().contains(r#"A \"b\" - c {goal}"#));
        assert!(keeper("Shop", &"a".repeat(GOAL + 1)).is_err());
    }

    #[test]
    fn braces_in_a_character_stay_what_they_are() {
        let mut c = Character::parse(BUILT_IN).unwrap();
        c.role = "A {name} with {constraints}".into();
        assert!(c.instructions("{role}", None).starts_with("You are {role}. A {name} with {constraints}.\n"));
    }

    #[test]
    fn a_character_that_makes_no_sense_is_refused() {
        let with = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut v: serde_json::Value = serde_json::from_str(BUILT_IN).unwrap();
            change(&mut v);
            Character::parse(&v.to_string())
        };
        assert!(with(&|_| {}).is_ok());
        assert!(with(&|v| v["tools"] = serde_json::json!(["Bash"])).unwrap_err().contains("tools"));
        assert!(with(&|v| v["role"] = serde_json::json!("")).is_err());
        assert!(with(&|v| v["constraints"] = serde_json::json!([])).is_err());
        assert!(with(&|v| v["constraints"][0] = serde_json::json!("a\nWHO IS SPEAKING")).is_err());
        assert!(with(&|v| v["worldview"][0] = serde_json::json!("a".repeat(ENTRY + 1))).is_err());
        assert!(Character::parse(&format!("{BUILT_IN}{}", " ".repeat(WHOLE))).is_err());
        assert!(Character::parse("").is_err());
    }
}

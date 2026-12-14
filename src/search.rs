//! Busca de modpacks Fabric no Modrinth (`GET /v2/search`) para a tela Descobrir.
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Relevance,
    Downloads,
    Follows,
    Newest,
    Updated,
}

impl Sort {
    pub const ALL: [Sort; 5] = [Sort::Relevance, Sort::Downloads, Sort::Follows, Sort::Newest, Sort::Updated];

    pub fn label(self) -> &'static str {
        match self {
            Sort::Relevance => "Relevância",
            Sort::Downloads => "Downloads",
            Sort::Follows => "Seguidores",
            Sort::Newest => "Mais novos",
            Sort::Updated => "Atualizados",
        }
    }

    pub fn index(self) -> &'static str {
        match self {
            Sort::Relevance => "relevance",
            Sort::Downloads => "downloads",
            Sort::Follows => "follows",
            Sort::Newest => "newest",
            Sort::Updated => "updated",
        }
    }
}

/// O que se procura: modpacks (tela Descobrir) ou mods (só dentro de um modpack).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    Modpack,
    Mod,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Query {
    pub kind: Kind,
    pub text: String,
    pub sort: Sort,
    pub mc: Option<String>,
    pub category: Option<String>,
    pub limit: usize,
    pub offset: usize,
}

impl Default for Query {
    fn default() -> Self {
        Query { kind: Kind::Modpack, text: String::new(), sort: Sort::Relevance, mc: None, category: None, limit: 20, offset: 0 }
    }
}

/// Facetas em JSON, montadas com `json!` (o texto do usuário nunca entra aqui).
pub fn facets(q: &Query) -> String {
    let project_type = match q.kind {
        Kind::Modpack => "project_type:modpack",
        Kind::Mod => "project_type:mod",
    };
    let mut groups = vec![json!([project_type]), json!(["categories:fabric"])];
    if let Some(mc) = &q.mc {
        groups.push(json!([format!("versions:{mc}")]));
    }
    if let Some(c) = &q.category {
        groups.push(json!([format!("categories:{c}")]));
    }
    Value::Array(groups).to_string()
}

/// Parâmetros da URL (o reqwest cuida da codificação).
pub fn query_params(q: &Query) -> Vec<(&'static str, String)> {
    let mut p = Vec::new();
    if !q.text.trim().is_empty() {
        p.push(("query", q.text.clone()));
    }
    p.push(("facets", facets(q)));
    p.push(("index", q.sort.index().to_string()));
    p.push(("limit", q.limit.to_string()));
    p.push(("offset", q.offset.to_string()));
    p
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Env {
    Client,
    ClientServer,
    Other,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Hit {
    pub slug: String,
    pub title: String,
    pub author: String,
    pub description: String,
    pub categories: Vec<String>,
    pub environment: Env,
    pub icon_url: Option<String>,
    pub downloads: u64,
    pub follows: u64,
    pub updated: String,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Page {
    pub hits: Vec<Hit>,
    pub total: usize,
}

fn parse_hit(h: &Value) -> Option<Hit> {
    let supported = h["versions"].as_array()?.iter().filter_map(Value::as_str).any(crate::modrinth::mc_supported);
    if !supported {
        return None;
    }
    let text = |k: &str| h[k].as_str().unwrap_or("").to_string();
    let environment = match (h["client_side"].as_str(), h["server_side"].as_str()) {
        (Some(c), Some("unsupported")) if c != "unsupported" => Env::Client,
        (Some(c), Some(s)) if c != "unsupported" && s != "unsupported" => Env::ClientServer,
        _ => Env::Other,
    };
    Some(Hit {
        slug: h["slug"].as_str()?.to_string(),
        title: h["title"].as_str()?.to_string(),
        author: text("author"),
        description: text("description"),
        categories: h["categories"].as_array().map(|a| a.iter().filter_map(|c| c.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        environment,
        icon_url: h["icon_url"].as_str().map(str::to_string),
        downloads: h["downloads"].as_u64().unwrap_or(0),
        follows: h["follows"].as_u64().unwrap_or(0),
        updated: text("date_modified"),
    })
}

/// Lê a resposta da busca; hits sem slug/título ou sem Minecraft suportado são descartados.
pub fn parse_search(v: &Value) -> Page {
    let hits = v["hits"].as_array().map(|a| a.iter().filter_map(parse_hit).collect()).unwrap_or_default();
    Page { hits, total: v["total_hits"].as_u64().unwrap_or(0) as usize }
}

pub async fn search(client: &reqwest::Client, q: &Query) -> anyhow::Result<Page> {
    let resp = client.get("https://api.modrinth.com/v2/search").query(&query_params(q)).send().await?;
    if !resp.status().is_success() {
        anyhow::bail!(crate::modrinth::meta_error(resp.status().as_u16()));
    }
    Ok(parse_search(&resp.json::<Value>().await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hit(slug: &str, versions: &[&str]) -> serde_json::Value {
        json!({"slug": slug, "title": "T", "author": "A", "description": "D", "categories": ["fabric", "lightweight"],
               "client_side": "required", "server_side": "unsupported", "icon_url": "https://cdn.modrinth.com/x.webp",
               "downloads": 19628427u64, "follows": 5124, "date_modified": "2026-11-14T17:16:52.017772+00:00", "versions": versions})
    }

    #[test]
    fn facets_have_modpack_and_fabric_and_optional_filters() {
        let f: serde_json::Value = serde_json::from_str(&facets(&Query::default())).unwrap();
        assert_eq!(f, json!([["project_type:modpack"], ["categories:fabric"]]));
        let q = Query { mc: Some("1.21.4".into()), category: Some("lightweight".into()), ..Default::default() };
        let f: serde_json::Value = serde_json::from_str(&facets(&q)).unwrap();
        assert_eq!(f, json!([["project_type:modpack"], ["categories:fabric"], ["versions:1.21.4"], ["categories:lightweight"]]));
    }

    #[test]
    fn facets_use_project_type_of_kind() {
        let q = Query { kind: Kind::Mod, mc: Some("1.21.4".into()), ..Default::default() };
        let f: serde_json::Value = serde_json::from_str(&facets(&q)).unwrap();
        assert_eq!(f, json!([["project_type:mod"], ["categories:fabric"], ["versions:1.21.4"]]));
    }

    #[test]
    fn default_kind_is_modpack() {
        assert_eq!(Query::default().kind, Kind::Modpack);
    }

    #[test]
    fn query_params_encode_text_as_a_plain_value() {
        let q = Query { text: "a&b=c\"[x]".into(), offset: 40, ..Default::default() };
        let p = query_params(&q);
        let get = |k: &str| p.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone());
        assert_eq!(get("query").as_deref(), Some("a&b=c\"[x]"));
        assert_eq!(get("offset").as_deref(), Some("40"));
        assert_eq!(get("limit").as_deref(), Some("20"));
        assert_eq!(get("index").as_deref(), Some("relevance"));
        assert!(get("facets").is_some());
    }

    #[test]
    fn query_params_blank_text_has_no_query() {
        let q = Query { text: "   ".into(), ..Default::default() };
        assert!(query_params(&q).iter().all(|(n, _)| *n != "query"));
    }

    #[test]
    fn sort_labels_and_indexes() {
        let got: Vec<_> = Sort::ALL.iter().map(|s| (s.label(), s.index())).collect();
        assert_eq!(
            got,
            vec![("Relevância", "relevance"), ("Downloads", "downloads"), ("Seguidores", "follows"), ("Mais novos", "newest"), ("Atualizados", "updated")]
        );
    }

    #[test]
    fn parse_extracts_fields_from_a_real_shaped_hit() {
        let p = parse_search(&json!({"hits": [hit("fabulously-optimized", &["1.20.1", "1.21.4"])], "total_hits": 967}));
        assert_eq!(p.total, 967);
        let h = &p.hits[0];
        assert_eq!((h.slug.as_str(), h.title.as_str(), h.author.as_str()), ("fabulously-optimized", "T", "A"));
        assert_eq!(h.downloads, 19628427);
        assert_eq!(h.follows, 5124);
        assert_eq!(h.environment, Env::Client);
        assert_eq!(h.categories, vec!["fabric".to_string(), "lightweight".to_string()]);
        assert_eq!(h.updated, "2026-11-14T17:16:52.017772+00:00");
    }

    #[test]
    fn parse_environment_variants() {
        let mut both = hit("a", &["1.21.4"]);
        both["server_side"] = json!("optional");
        let mut odd = hit("b", &["1.21.4"]);
        odd["client_side"] = json!("unsupported");
        let p = parse_search(&json!({"hits": [both, odd], "total_hits": 2}));
        assert_eq!(p.hits[0].environment, Env::ClientServer);
        assert_eq!(p.hits[1].environment, Env::Other);
    }

    #[test]
    fn parse_drops_unsupported_and_incomplete_hits() {
        let mut no_slug = hit("x", &["1.21.4"]);
        no_slug.as_object_mut().unwrap().remove("slug");
        let mut no_versions = hit("y", &["1.21.4"]);
        no_versions.as_object_mut().unwrap().remove("versions");
        let v = json!({"hits": [hit("old", &["1.12.2"]), no_slug, no_versions, hit("ok", &["1.12.2", "1.19.2"])], "total_hits": 4});
        let slugs: Vec<_> = parse_search(&v).hits.into_iter().map(|h| h.slug).collect();
        assert_eq!(slugs, vec!["ok".to_string()]);
    }

    #[test]
    fn parse_icon_null_and_empty_description_ok() {
        let mut h = hit("ok", &["1.21.4"]);
        h["icon_url"] = json!(null);
        h["description"] = json!("");
        let p = parse_search(&json!({"hits": [h], "total_hits": 1}));
        assert_eq!(p.hits[0].icon_url, None);
        assert_eq!(p.hits[0].description, "");
    }

    #[test]
    fn parse_total_hits_missing_is_zero() {
        assert_eq!(parse_search(&json!({"hits": []})).total, 0);
        assert_eq!(parse_search(&json!("lixo")).hits.len(), 0);
    }

    #[test]
    #[ignore = "usa a rede"]
    fn search_real_mod() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let client = crate::launcher::http_client().unwrap();
        let q = Query { text: "sodium".into(), kind: Kind::Mod, mc: Some("1.21.4".into()), ..Default::default() };
        let page = rt.block_on(search(&client, &q)).unwrap();
        assert!(page.hits.iter().any(|h| h.slug == "sodium"));
    }

    #[test]
    #[ignore = "usa a rede"]
    fn search_real_modrinth() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let client = crate::launcher::http_client().unwrap();
        let q = Query { text: "fabulously".into(), ..Default::default() };
        let page = rt.block_on(search(&client, &q)).unwrap();
        assert!(page.hits.iter().any(|h| h.slug == "fabulously-optimized"));
    }
}

use super::*;
use std::collections::VecDeque;

// Take one snapshot so renaming a file cannot move an edge to another note.
pub(super) fn get(db: &Connection, request: &Value) -> Result<Value> {
    let limit = request["limit"].as_u64().unwrap_or(100).clamp(1, 500) as usize;
    let depth = request["depth"].as_u64().unwrap_or(1).clamp(1, 5) as usize;
    let query = key(request["query"].as_str().unwrap_or("").trim());
    let orphans = request["orphans"].as_bool().unwrap_or(true);
    let path = request["path"].as_str().filter(|s| !s.is_empty());
    let tx = db.unchecked_transaction()?;
    let paths = tx
        .prepare("SELECT path FROM files ORDER BY path")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let indexes: HashMap<&str, usize> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| (p.as_str(), i))
        .collect();
    let center = path.and_then(|p| indexes.get(p).copied());
    if path.is_some() && center.is_none() {
        return Ok(json!({"nodes":[],"edges":[],"truncated":false}));
    }
    let mut neighbors = vec![BTreeSet::new(); paths.len()];
    let mut edges = BTreeSet::new();
    {
        let mut statement = tx.prepare("SELECT target,path FROM links ORDER BY target,path")?;
        let mut rows = statement.query([])?;
        let mut last = String::new();
        let mut destination = None;
        while let Some(row) = rows.next()? {
            let target = row.get_ref(0)?.as_str()?;
            if target != last {
                last = target.to_owned();
                destination = match Vault::resolve_key(&tx, target)?.as_slice() {
                    [unique] => indexes.get(unique.as_str()).copied(),
                    _ => None,
                }
            }
            let Some(to) = destination else { continue };
            let Some(&from) = indexes.get(row.get_ref(1)?.as_str()?) else {
                continue;
            };
            if from != to {
                neighbors[from].insert(to);
                neighbors[to].insert(from);
                edges.insert((from, to));
            }
        }
    }
    tx.commit()?;
    let mut distance = vec![usize::MAX; paths.len()];
    if let Some(first) = center {
        distance[first] = 0;
        let mut queue = VecDeque::from([first]);
        while let Some(i) = queue.pop_front() {
            if distance[i] == depth {
                continue;
            }
            for &j in &neighbors[i] {
                if distance[j] == usize::MAX {
                    distance[j] = distance[i] + 1;
                    queue.push_back(j);
                }
            }
        }
    }
    let mut chosen: Vec<_> = (0..paths.len())
        .filter(|&i| {
            center == Some(i)
                || ((center.is_none() || distance[i] <= depth)
                    && (orphans || !neighbors[i].is_empty())
                    && (query.is_empty() || key(&paths[i]).contains(&query)))
        })
        .collect();
    chosen.sort_by_key(|&i| (distance[i], std::cmp::Reverse(neighbors[i].len()), i));
    let mut truncated = chosen.len() > limit;
    chosen.truncate(limit);
    let mut mapped = vec![None; paths.len()];
    let mut titles = HashMap::new();
    let mut names = vec![];
    for (i, &n) in chosen.iter().enumerate() {
        mapped[n] = Some(i);
        let stem = &paths[n][..paths[n].len() - 3];
        let title = stem.rsplit('/').next().unwrap_or(stem);
        *titles.entry(key(title)).or_insert(0) += 1;
        names.push((stem, title));
    }
    let mut visible = vec![];
    for (from, to) in edges {
        if let (Some(a), Some(b)) = (mapped[from], mapped[to]) {
            // A complete graph can otherwise bury every label and stall native canvases.
            if visible.len() >= chosen.len() * 8 {
                truncated = true;
                break;
            }
            visible.push((a, b));
        }
    }
    let positions = layout(chosen.len(), &visible, center.is_some());
    let nodes:Vec<_>=chosen.iter().enumerate().map(|(i,&n)| {
        let (stem,title)=names[i];
        let label=if titles[&key(title)]>1 {stem} else {title};
        json!({"path":paths[n],"label":label,"degree":neighbors[n].len(),"x":positions[i].0,"y":positions[i].1})
    }).collect();
    let edges: Vec<_> = visible
        .into_iter()
        .map(|(a, b)| json!({"source":a,"target":b}))
        .collect();
    Ok(json!({"nodes":nodes,"edges":edges,"truncated":truncated}))
}

// A deterministic sunflower seed avoids jitter on reopen. Spring forces place linked
// notes together, while disconnected notes repel one another and remain selectable.
fn layout(count: usize, edges: &[(usize, usize)], local: bool) -> Vec<(f64, f64)> {
    let mut points: Vec<_> = (0..count)
        .map(|i| {
            let a = 2.399963229728653 * i as f64;
            let r = 0.44 * (i as f64 / count as f64).sqrt();
            (0.5 + r * a.cos(), 0.5 + r * a.sin())
        })
        .collect();
    if edges.is_empty() {
        return points;
    }
    let k = 0.63 / (count as f64).sqrt();
    let mut force = vec![(0., 0.); count];
    for step in 0..56 {
        force.fill((0., 0.));
        for i in 0..count {
            let (x, y) = points[i];
            for j in 0..i {
                let (dx, dy) = (x - points[j].0, y - points[j].1);
                let factor = k * k / (dx * dx + dy * dy).max(0.00001);
                force[i].0 += dx * factor;
                force[i].1 += dy * factor;
                force[j].0 -= dx * factor;
                force[j].1 -= dy * factor;
            }
        }
        for &(i, j) in edges {
            let (dx, dy) = (points[i].0 - points[j].0, points[i].1 - points[j].1);
            let factor = (dx * dx + dy * dy).sqrt() / k;
            force[i].0 -= dx * factor;
            force[i].1 -= dy * factor;
            force[j].0 += dx * factor;
            force[j].1 += dy * factor;
        }
        let step_size = 0.06 * (1. - step as f64 / 56.);
        for (i, (x, y)) in points.iter_mut().enumerate() {
            if local && i == 0 {
                continue;
            }
            let (dx, dy) = (force[i].0 + (0.5 - *x), force[i].1 + (0.5 - *y));
            let scale = step_size / (dx * dx + dy * dy).sqrt().max(step_size);
            *x += dx * scale;
            *y += dy * scale;
        }
    }
    let radius = points
        .iter()
        .map(|&(x, y)| (x - 0.5).abs().max((y - 0.5).abs()))
        .fold(0.01, f64::max);
    for (x, y) in &mut points {
        *x = 0.5 + (*x - 0.5) * 0.46 / radius;
        *y = 0.5 + (*y - 0.5) * 0.46 / radius;
    }
    points
}

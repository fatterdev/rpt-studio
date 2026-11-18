use rpt_reader::Rpt;

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: dump_areas <file.rpt>");
    let rpt = Rpt::open(&path).expect("open failed");
    let report = rpt.report();
    println!("title: {:?}", report.summary_info.title);
    println!("has_saved_data: {}", report.has_saved_data);
    println!(
        "field_definitions: {}",
        report.data_definition.field_definitions.len()
    );
    println!("tables: {}", report.database.tables.len());
    for table in &report.database.tables {
        println!(
            "  table {:?} alias {:?} columns {}",
            table.name,
            table.alias,
            table.data_fields.len()
        );
    }
    println!("groups: {}", report.data_definition.groups.len());
    println!("subreports: {}", report.subreports.len());
    for (i, sub) in report.subreports.iter().enumerate() {
        println!("  subreport {i}: {:?}", sub.name);
    }
    println!("areas: {}", report.report_definition.areas.len());
    for area in &report.report_definition.areas {
        println!(
            "  area {:?} {:?} suppress={} sections={}",
            area.kind,
            area.name,
            area.format.base.suppress,
            area.sections.len()
        );
        for section in &area.sections {
            println!(
                "    section {:?} suppress={} objects={} ({} fields, {} text, {} other)",
                section.name,
                section.format.base.suppress,
                section.objects.len(),
                section
                    .objects
                    .iter()
                    .filter(|o| matches!(o.kind, rpt_model::ReportObjectKind::Field(_)))
                    .count(),
                section
                    .objects
                    .iter()
                    .filter(|o| matches!(o.kind, rpt_model::ReportObjectKind::Text(_)))
                    .count(),
                section
                    .objects
                    .iter()
                    .filter(|o| {
                        !matches!(
                            o.kind,
                            rpt_model::ReportObjectKind::Field(_)
                                | rpt_model::ReportObjectKind::Text(_)
                                | rpt_model::ReportObjectKind::FieldHeading(_)
                        )
                    })
                    .count()
            );
        }
    }
}

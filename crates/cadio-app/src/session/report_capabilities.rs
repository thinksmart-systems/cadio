//! The supported and refused operations shown by both the report and the inspector.
pub(crate) fn report_capabilities(
    matrix: &[(cadio_kernel::Capability, cadio_kernel::Support)],
) -> (Vec<String>, Vec<String>) {
    let refusals = matrix
        .iter()
        .filter_map(|(capability, support)| match support {
            cadio_kernel::Support::Unsupported(reason) => {
                Some(format!("{}: {reason}", capability.label()))
            }
            cadio_kernel::Support::Supported(_) => None,
        })
        .collect::<Vec<_>>();
    let mut claims = matrix
        .iter()
        .filter(|(_, support)| matches!(support, cadio_kernel::Support::Supported(_)))
        .map(|(capability, _)| format!("{}: {}", capability.label(), capability.closure()))
        .collect::<Vec<_>>();
    // The foundation the operations stand on is graded in the same report: a bedrock item with no evidence level
    // would be invisible exactly where a reader looks for what is proven.
    for (bedrock, support) in cadio_kernel::bedrock_matrix() {
        if let cadio_kernel::Support::Supported(evidence) = support {
            claims.push(format!("{} ({evidence:?})", bedrock.label()));
        }
    }
    (claims, refusals)
}

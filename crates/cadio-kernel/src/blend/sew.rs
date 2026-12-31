use super::*;

impl Sink {
    pub(super) fn sew_edge(
        &mut self,
        sheet: &Body,
        se_id: EntityId,
    ) -> Result<(EntityId, bool), KernelError> {
        let se = sheet.edge(se_id).ok_or(KernelError::Degenerate {
            what: "split sheet missing edge",
        })?;
        let sv0 = sheet
            .vertex(se.vertices[0])
            .ok_or(KernelError::Degenerate {
                what: "split sheet missing vertex",
            })?;
        let sv1 = sheet
            .vertex(se.vertices[1])
            .ok_or(KernelError::Degenerate {
                what: "split sheet missing vertex",
            })?;
        let p0 = sv0.point;
        let p1 = sv1.point;
        let sc = sheet.curve(se.curve).ok_or(KernelError::Degenerate {
            what: "split sheet missing curve",
        })?;
        let pm = sc.point_at(0.5);
        let reach = (self.tolerance.linear() * 32.0)
            .max(se.tolerance.linear() * 4.0)
            .max(sv0.tolerance.linear())
            .max(sv1.tolerance.linear());
        for existing in &self.edges {
            let ep0 = self.point_of(existing.vertices[0]);
            let ep1 = self.point_of(existing.vertices[1]);
            let epm = self.curves.get(existing.curve.0).map(|c| c.point_at(0.5));
            if let (Some(ep0), Some(ep1), Some(epm)) = (ep0, ep1, epm)
                && epm.distance(pm) <= reach
            {
                if ep0.distance(p0) <= reach && ep1.distance(p1) <= reach {
                    return Ok((existing.id, false));
                }
                if ep0.distance(p1) <= reach && ep1.distance(p0) <= reach {
                    return Ok((existing.id, true));
                }
            }
        }
        let v0 = self.vertex_at_tol(p0, sv0.tolerance);
        let v1 = self.vertex_at_tol(p1, sv1.tolerance);
        let new_id = self.push_edge_tol(sc.clone(), [v0, v1], se.tolerance);
        Ok((new_id, false))
    }
}

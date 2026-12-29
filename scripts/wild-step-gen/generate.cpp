// Independently authored Open CASCADE 7.9 generator for Cadio's 50-case Wild STEP benchmark.
// Produces 50 deterministic, clean-provenance industrial STEP AP203/AP214/AP242 parts and
// assemblies covering analytic solids, booleans, fillets, chamfers, revolves, sweeps, shells,
// trimmed NURBS, periodic seams, non-mm units, and multi-body / nested assemblies.

#include <BRepAlgoAPI_Common.hxx>
#include <BRepAlgoAPI_Cut.hxx>
#include <BRepAlgoAPI_Fuse.hxx>
#include <BRepBuilderAPI_MakeEdge.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepBuilderAPI_MakeSolid.hxx>
#include <BRepBuilderAPI_MakeWire.hxx>
#include <BRepBuilderAPI_Sewing.hxx>
#include <BRepBuilderAPI_Transform.hxx>
#include <BRepCheck_Analyzer.hxx>
#include <BRepFilletAPI_MakeChamfer.hxx>
#include <BRepFilletAPI_MakeFillet.hxx>
#include <BRepGProp.hxx>
#include <BRepOffsetAPI_MakePipe.hxx>
#include <BRepOffsetAPI_MakePipeShell.hxx>
#include <BRepOffsetAPI_MakeThickSolid.hxx>
#include <BRepOffsetAPI_ThruSections.hxx>
#include <BRepPrimAPI_MakeBox.hxx>
#include <BRepPrimAPI_MakeCone.hxx>
#include <BRepPrimAPI_MakeCylinder.hxx>
#include <BRepPrimAPI_MakePrism.hxx>
#include <BRepPrimAPI_MakeRevol.hxx>
#include <BRepPrimAPI_MakeSphere.hxx>
#include <BRepPrimAPI_MakeTorus.hxx>
#include <GC_MakeArcOfCircle.hxx>
#include <GProp_GProps.hxx>
#include <GeomAPI_PointsToBSpline.hxx>
#include <GeomAPI_PointsToBSplineSurface.hxx>
#include <Geom_BSplineCurve.hxx>
#include <Geom_BSplineSurface.hxx>
#include <Geom_Circle.hxx>
#include <Geom_Ellipse.hxx>
#include <Interface_Static.hxx>
#include <STEPCAFControl_Writer.hxx>
#include <STEPControl_Writer.hxx>
#include <TColgp_Array1OfPnt.hxx>
#include <TColgp_Array2OfPnt.hxx>
#include <TDataStd_Name.hxx>
#include <TDocStd_Document.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopLoc_Location.hxx>
#include <TopTools_IndexedDataMapOfShapeListOfShape.hxx>
#include <TopTools_IndexedMapOfShape.hxx>
#include <TopTools_ListOfShape.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Compound.hxx>
#include <TopoDS_Edge.hxx>
#include <TopoDS_Face.hxx>
#include <TopoDS_Shape.hxx>
#include <TopoDS_Wire.hxx>
#include <XCAFApp_Application.hxx>
#include <XCAFDoc_DocumentTool.hxx>
#include <XCAFDoc_ShapeTool.hxx>
#include <gp_Ax1.hxx>
#include <gp_Ax2.hxx>
#include <gp_Circ.hxx>
#include <gp_Dir.hxx>
#include <gp_Elips.hxx>
#include <gp_Pnt.hxx>
#include <gp_Trsf.hxx>
#include <gp_Vec.hxx>

#include <algorithm>
#include <cctype>
#include <cmath>
#include <filesystem>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

namespace fs = std::filesystem;

namespace {

constexpr double kPi = 3.14159265358979323846;

struct CaseRecord {
    std::string id;
    std::string file;
    std::string category;
    std::string schema;
    std::string unit;
    bool is_assembly = false;
    int expected_solids = 0;
    int expected_faces = 0;
    double expected_volume_mm3 = 0.0;
    double expected_area_mm2 = 0.0;
    std::string description;
};

struct ShapeStats {
    int solids = 0;
    int faces = 0;
    double volume = 0.0;
    double area = 0.0;
};

ShapeStats measureShape(const TopoDS_Shape& shape) {
    if (shape.IsNull()) {
        throw std::runtime_error("Generated shape is null");
    }
    BRepCheck_Analyzer check(shape);
    if (!check.IsValid()) {
        throw std::runtime_error("Generated shape failed BRepCheck_Analyzer::IsValid()");
    }
    ShapeStats st;
    for (TopExp_Explorer it(shape, TopAbs_SOLID); it.More(); it.Next()) {
        ++st.solids;
        GProp_GProps vprops;
        BRepGProp::VolumeProperties(it.Current(), vprops, 1e-7);
        st.volume += vprops.Mass();
        GProp_GProps sprops;
        BRepGProp::SurfaceProperties(it.Current(), sprops, 1e-7);
        st.area += sprops.Mass();
    }
    for (TopExp_Explorer it(shape, TopAbs_FACE); it.More(); it.Next()) {
        ++st.faces;
    }
    if (st.solids <= 0 || !std::isfinite(st.volume) || st.volume <= 0.0) {
        throw std::runtime_error("Generated shape has no positive-volume solid");
    }
    return st;
}

TopoDS_Shape makeBox(double x0, double y0, double z0, double dx, double dy, double dz) {
    return BRepPrimAPI_MakeBox(gp_Pnt(x0, y0, z0), dx, dy, dz).Shape();
}

TopoDS_Shape makeCylinder(const gp_Ax2& ax, double r, double h) {
    return BRepPrimAPI_MakeCylinder(ax, r, h).Shape();
}

TopoDS_Shape makeCylZ(double cx, double cy, double z0, double r, double h) {
    return makeCylinder(gp_Ax2(gp_Pnt(cx, cy, z0), gp_Dir(0, 0, 1)), r, h);
}

TopoDS_Shape fuseShapes(const TopoDS_Shape& a, const TopoDS_Shape& b) {
    BRepAlgoAPI_Fuse op(a, b);
    op.Build();
    if (!op.IsDone()) throw std::runtime_error("BRepAlgoAPI_Fuse failed");
    return op.Shape();
}

TopoDS_Shape cutShapes(const TopoDS_Shape& a, const TopoDS_Shape& b) {
    BRepAlgoAPI_Cut op(a, b);
    op.Build();
    if (!op.IsDone()) throw std::runtime_error("BRepAlgoAPI_Cut failed");
    return op.Shape();
}

TopoDS_Shape commonShapes(const TopoDS_Shape& a, const TopoDS_Shape& b) {
    BRepAlgoAPI_Common op(a, b);
    op.Build();
    if (!op.IsDone()) throw std::runtime_error("BRepAlgoAPI_Common failed");
    return op.Shape();
}

TopoDS_Shape translateShape(const TopoDS_Shape& s, double dx, double dy, double dz) {
    gp_Trsf t;
    t.SetTranslation(gp_Vec(dx, dy, dz));
    return BRepBuilderAPI_Transform(s, t, true).Shape();
}

TopoDS_Shape rotateZShape(const TopoDS_Shape& s, double deg) {
    gp_Trsf t;
    t.SetRotation(gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), deg * kPi / 180.0);
    return BRepBuilderAPI_Transform(s, t, true).Shape();
}

TopoDS_Wire makePolygonWireXZ(const std::vector<std::pair<double, double>>& pts) {
    BRepBuilderAPI_MakeWire mw;
    const size_t n = pts.size();
    for (size_t i = 0; i < n; ++i) {
        const auto& a = pts[i];
        const auto& b = pts[(i + 1) % n];
        mw.Add(BRepBuilderAPI_MakeEdge(gp_Pnt(a.first, 0.0, a.second),
                                       gp_Pnt(b.first, 0.0, b.second)));
    }
    if (!mw.IsDone()) throw std::runtime_error("Polygon XZ wire failed");
    return mw.Wire();
}

TopoDS_Wire makePolygonWireXY(const std::vector<std::pair<double, double>>& pts, double z) {
    BRepBuilderAPI_MakeWire mw;
    const size_t n = pts.size();
    for (size_t i = 0; i < n; ++i) {
        const auto& a = pts[i];
        const auto& b = pts[(i + 1) % n];
        mw.Add(BRepBuilderAPI_MakeEdge(gp_Pnt(a.first, a.second, z),
                                       gp_Pnt(b.first, b.second, z)));
    }
    if (!mw.IsDone()) throw std::runtime_error("Polygon XY wire failed");
    return mw.Wire();
}

TopoDS_Wire makeSlotWireXY(double half_len, double r, double z) {
    gp_Pnt p1(-half_len, -r, z);
    gp_Pnt p2(half_len, -r, z);
    gp_Pnt p3(half_len, r, z);
    gp_Pnt p4(-half_len, r, z);
    gp_Pnt mid_r(half_len + r, 0.0, z);
    gp_Pnt mid_l(-half_len - r, 0.0, z);
    BRepBuilderAPI_MakeWire mw;
    mw.Add(BRepBuilderAPI_MakeEdge(p1, p2));
    mw.Add(BRepBuilderAPI_MakeEdge(GC_MakeArcOfCircle(p2, mid_r, p3).Value()));
    mw.Add(BRepBuilderAPI_MakeEdge(p3, p4));
    mw.Add(BRepBuilderAPI_MakeEdge(GC_MakeArcOfCircle(p4, mid_l, p1).Value()));
    if (!mw.IsDone()) throw std::runtime_error("Slot wire failed");
    return mw.Wire();
}

gp_Pnt faceCenter(const TopoDS_Face& f) {
    GProp_GProps sp;
    BRepGProp::SurfaceProperties(f, sp);
    return sp.CentreOfMass();
}

std::pair<gp_Pnt, gp_Pnt> edgeEndpoints(const TopoDS_Edge& e) {
    TopoDS_Vertex v1, v2;
    TopExp::Vertices(e, v1, v2);
    return {BRep_Tool::Pnt(v1), BRep_Tool::Pnt(v2)};
}

// Normalize non-deterministic STEP header metadata (timestamp, path, processor version tags)
// so regenerating on any machine produces byte-identical clean-provenance output with zero host paths.
void sanitizeStepHeader(const fs::path& file_path, const std::string& bare_name) {
    std::ifstream in(file_path, std::ios::binary);
    if (!in) throw std::runtime_error("Failed to open STEP for sanitization: " + file_path.string());
    std::ostringstream buf;
    buf << in.rdbuf();
    in.close();
    std::string text = buf.str();

    const std::string needle = "FILE_NAME(";
    const auto pos = text.find(needle);
    if (pos != std::string::npos) {
        const auto end = text.find(");", pos);
        if (end != std::string::npos) {
            std::ostringstream repl;
            repl << "FILE_NAME('" << bare_name
                 << "','2026-01-01T00:00:00',('Cadio'),('Cadio'),"
                 << "'Open CASCADE 7.9 STEP generator','Cadio Wild STEP Benchmark','')";
            text.replace(pos, end - pos + 2, repl.str() + ";");
        }
    }

    // Normalize AP203 wall-clock date/time and host person/organization entities for
    // clean provenance and cross-machine SHA-256 determinism.
    auto normalizeCall = [&](const std::string& prefix, const std::string& replacement_args, bool keep_last_ref) {
        size_t p = 0;
        while ((p = text.find(prefix, p)) != std::string::npos) {
            if (p > 0) {
                const unsigned char prev = static_cast<unsigned char>(text[p - 1]);
                if (std::isalnum(prev) || prev == '_') {
                    p += prefix.size();
                    continue;
                }
            }
            const size_t open = p + prefix.size();
            const size_t close = text.find(");", open);
            if (close == std::string::npos) break;
            std::string repl = replacement_args;
            if (keep_last_ref) {
                const size_t last_comma = text.rfind(',', close);
                if (last_comma != std::string::npos && last_comma >= open) {
                    repl += text.substr(last_comma, close - last_comma);
                }
            }
            text.replace(open, close - open, repl);
            p = open + repl.size() + 2;
        }
    };
    normalizeCall("CALENDAR_DATE(", "2026,1,1", false);
    normalizeCall("LOCAL_TIME(", "0,0,0.", true);
    normalizeCall("COORDINATED_UNIVERSAL_TIME_OFFSET(", "0,0,.AHEAD.", false);
    normalizeCall("PERSON(", "'Cadio','','',$,$,$", false);
    normalizeCall("ORGANIZATION(", "'Cadio','Unspecified',''", false);

    // Normalize line endings to LF for cross-platform SHA-256 determinism.
    text.erase(std::remove(text.begin(), text.end(), '\r'), text.end());

    std::ofstream out(file_path, std::ios::binary | std::ios::trunc);
    out << text;
    if (!out) throw std::runtime_error("Failed to write sanitized STEP: " + file_path.string());
}

void writeSingleStep(
    const fs::path& out_dir,
    const std::string& file_name,
    const TopoDS_Shape& shape,
    const std::string& schema,
    const std::string& unit) {
    Interface_Static::SetCVal("xstep.cascade.unit", "MM");
    Interface_Static::SetCVal("write.step.unit", unit.c_str());
    Interface_Static::SetCVal("write.step.schema", schema.c_str());
    Interface_Static::SetCVal("write.step.product.name", file_name.c_str());

    STEPControl_Writer writer;
    if (writer.Transfer(shape, STEPControl_AsIs) != IFSelect_RetDone) {
        throw std::runtime_error("STEPControl_Writer::Transfer failed for " + file_name);
    }
    const fs::path full_path = out_dir / file_name;
    if (writer.Write(full_path.c_str()) != IFSelect_RetDone) {
        throw std::runtime_error("STEPControl_Writer::Write failed for " + file_name);
    }
    // Reset defaults immediately.
    Interface_Static::SetCVal("write.step.unit", "MM");
    Interface_Static::SetCVal("write.step.schema", "AP214IS");
    sanitizeStepHeader(full_path, file_name);
}

void writeXcafStep(
    const fs::path& out_dir,
    const std::string& file_name,
    const Handle(TDocStd_Document)& doc,
    const std::string& schema,
    const std::string& unit) {
    Interface_Static::SetCVal("xstep.cascade.unit", "MM");
    Interface_Static::SetCVal("write.step.unit", unit.c_str());
    Interface_Static::SetCVal("write.step.schema", schema.c_str());

    STEPCAFControl_Writer writer;
    writer.SetNameMode(true);
    writer.SetColorMode(false);
    writer.SetLayerMode(false);
    if (!writer.Transfer(doc, STEPControl_AsIs)) {
        throw std::runtime_error("STEPCAFControl_Writer::Transfer failed for " + file_name);
    }
    const fs::path full_path = out_dir / file_name;
    if (writer.Write(full_path.c_str()) != IFSelect_RetDone) {
        throw std::runtime_error("STEPCAFControl_Writer::Write failed for " + file_name);
    }
    Interface_Static::SetCVal("write.step.unit", "MM");
    Interface_Static::SetCVal("write.step.schema", "AP214IS");
    sanitizeStepHeader(full_path, file_name);
}

Handle(TDocStd_Document) newXcafDoc() {
    Handle(XCAFApp_Application) app = XCAFApp_Application::GetApplication();
    Handle(TDocStd_Document) doc;
    app->NewDocument("MDTV-XCAF", doc);
    XCAFDoc_DocumentTool::SetLengthUnit(doc, 1.0, UnitsMethods_LengthUnit_Millimeter);
    return doc;
}

void setLabelName(const TDF_Label& lbl, const std::string& name) {
    TDataStd_Name::Set(lbl, TCollection_ExtendedString(name.c_str()));
}

// ---------- Category A: Flanges, Rings & Multi-Bore Plates ----------

TopoDS_Shape build01BoltedPipeFlange() {
    TopoDS_Shape s = makeCylZ(0, 0, 0, 35.0, 10.0);
    s = fuseShapes(s, makeCylZ(0, 0, 0, 18.0, 22.0));
    s = cutShapes(s, makeCylZ(0, 0, -2.0, 11.0, 26.0));
    for (int i = 0; i < 4; ++i) {
        const double a = i * (kPi / 2.0);
        s = cutShapes(s, makeCylZ(26.0 * std::cos(a), 26.0 * std::sin(a), -2.0, 3.5, 14.0));
    }
    return s;
}

TopoDS_Shape build02MountingPlateCounterbored() {
    TopoDS_Shape s = makeBox(-30, -20, 0, 60, 40, 14);
    for (double x : {-16.0, 16.0}) {
        s = cutShapes(s, makeCylZ(x, 0, -2.0, 3.5, 18.0));
        s = cutShapes(s, makeCylZ(x, 0, 8.0, 7.0, 10.0));
    }
    return s;
}

TopoDS_Shape build03SlottedBracketPlate() {
    TopoDS_Face outer = BRepBuilderAPI_MakeFace(makeSlotWireXY(22.0, 14.0, 0.0));
    TopoDS_Shape plate = BRepPrimAPI_MakePrism(outer, gp_Vec(0, 0, 8.0)).Shape();
    TopoDS_Face slot = BRepBuilderAPI_MakeFace(makeSlotWireXY(10.0, 4.5, -2.0));
    TopoDS_Shape slot_cut = BRepPrimAPI_MakePrism(slot, gp_Vec(0, 0, 12.0)).Shape();
    return cutShapes(plate, slot_cut);
}

TopoDS_Shape build04EccentricRingHub() {
    TopoDS_Shape s = makeCylZ(0, 0, 0, 24.0, 16.0);
    s = cutShapes(s, makeCylZ(5.0, 0, -2.0, 9.0, 20.0));
    s = cutShapes(s, makeBox(12.0, -3.0, -2.0, 6.0, 6.0, 20.0));
    return s;
}

TopoDS_Shape build05HexFlangeNut() {
    std::vector<std::pair<double, double>> hex;
    for (int i = 0; i < 6; ++i) {
        const double a = i * (kPi / 3.0);
        hex.emplace_back(14.0 * std::cos(a), 14.0 * std::sin(a));
    }
    TopoDS_Face hex_face = BRepBuilderAPI_MakeFace(makePolygonWireXY(hex, 0.0));
    TopoDS_Shape hex_body = BRepPrimAPI_MakePrism(hex_face, gp_Vec(0, 0, 12.0)).Shape();
    TopoDS_Shape bevel = BRepPrimAPI_MakeCone(gp_Ax2(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), 22.0, 9.0, 13.0).Shape();
    TopoDS_Shape nut = commonShapes(hex_body, bevel);
    nut = fuseShapes(nut, makeCylZ(0, 0, 0, 16.0, 3.0));
    nut = cutShapes(nut, makeCylZ(0, 0, -2.0, 6.0, 16.0));
    return nut;
}

// ---------- Category B: Ribbed & Filleted Housings / Castings ----------

TopoDS_Shape build06FilletedEnclosureBlock() {
    TopoDS_Shape box = makeBox(-20, -15, 0, 40, 30, 18);
    BRepFilletAPI_MakeFillet mf(box);
    for (TopExp_Explorer it(box, TopAbs_EDGE); it.More(); it.Next()) {
        const TopoDS_Edge& e = TopoDS::Edge(it.Current());
        auto [p1, p2] = edgeEndpoints(e);
        const bool is_vert = std::abs(p1.X() - p2.X()) < 1e-6 && std::abs(p1.Y() - p2.Y()) < 1e-6;
        const bool is_top = std::abs(p1.Z() - 18.0) < 1e-6 && std::abs(p2.Z() - 18.0) < 1e-6;
        if (is_vert) mf.Add(4.0, e);
        else if (is_top) mf.Add(2.0, e);
    }
    mf.Build();
    if (!mf.IsDone()) throw std::runtime_error("06 fillet failed");
    return mf.Shape();
}

TopoDS_Shape build07RibbedMotorHousing() {
    TopoDS_Shape s = makeBox(-32, -22, 0, 64, 44, 6);
    s = fuseShapes(s, makeCylZ(-10, 0, 0, 10.0, 20.0));
    s = fuseShapes(s, makeBox(-2, -7, 6, 26, 4, 8));
    s = fuseShapes(s, makeBox(-2, 3, 6, 26, 4, 8));
    s = cutShapes(s, makeCylZ(-10, 0, -2, 5.0, 24.0));
    return s;
}

TopoDS_Shape build08FilletedLBracket() {
    TopoDS_Shape base = makeBox(0, -15, 0, 36, 30, 6);
    TopoDS_Shape wall = makeBox(0, -15, 0, 6, 30, 30);
    TopoDS_Shape s = fuseShapes(base, wall);
    BRepFilletAPI_MakeFillet mf(s);
    for (TopExp_Explorer it(s, TopAbs_EDGE); it.More(); it.Next()) {
        const TopoDS_Edge& e = TopoDS::Edge(it.Current());
        auto [p1, p2] = edgeEndpoints(e);
        if (std::abs(p1.X() - 6.0) < 1e-5 && std::abs(p2.X() - 6.0) < 1e-5
            && std::abs(p1.Z() - 6.0) < 1e-5 && std::abs(p2.Z() - 6.0) < 1e-5) {
            mf.Add(3.0, e);
        }
    }
    mf.Build();
    if (!mf.IsDone()) throw std::runtime_error("08 fillet failed");
    s = mf.Shape();
    s = cutShapes(s, makeCylZ(22, 0, -2, 4.0, 10.0));
    return s;
}

TopoDS_Shape build09ChamferedManifoldBlock() {
    TopoDS_Shape box = makeBox(-18, -14, 0, 36, 28, 22);
    BRepFilletAPI_MakeChamfer mc(box);
    TopTools_IndexedDataMapOfShapeListOfShape ef_map;
    TopExp::MapShapesAndAncestors(box, TopAbs_EDGE, TopAbs_FACE, ef_map);
    for (int i = 1; i <= ef_map.Extent(); ++i) {
        const TopoDS_Edge& e = TopoDS::Edge(ef_map.FindKey(i));
        auto [p1, p2] = edgeEndpoints(e);
        if (std::abs(p1.Z() - 22.0) < 1e-5 && std::abs(p2.Z() - 22.0) < 1e-5) {
            mc.Add(2.0, e);
        }
    }
    mc.Build();
    if (!mc.IsDone()) throw std::runtime_error("09 chamfer failed");
    TopoDS_Shape s = mc.Shape();
    s = cutShapes(s, makeCylZ(0, 0, -2, 4.5, 26.0));
    s = cutShapes(s, makeCylinder(gp_Ax2(gp_Pnt(-22, 0, 11), gp_Dir(1, 0, 0)), 3.5, 44.0));
    return s;
}

TopoDS_Shape build10VariableFilletLug() {
    TopoDS_Shape s = makeBox(-20, -12, 0, 40, 24, 14);
    BRepFilletAPI_MakeFillet mf(s);
    for (TopExp_Explorer it(s, TopAbs_EDGE); it.More(); it.Next()) {
        const TopoDS_Edge& e = TopoDS::Edge(it.Current());
        auto [p1, p2] = edgeEndpoints(e);
        const bool long_top = std::abs(p1.Z() - 14.0) < 1e-5 && std::abs(p2.Z() - 14.0) < 1e-5
            && std::abs(p1.Y() - p2.Y()) < 1e-5;
        if (long_top) {
            mf.Add(1.5, 4.5, e);
        }
    }
    mf.Build();
    if (!mf.IsDone()) throw std::runtime_error("10 variable fillet failed");
    return cutShapes(mf.Shape(), makeCylZ(0, 0, -2, 4.0, 18.0));
}

// ---------- Category C: Revolved & Turned Industrial Parts ----------

TopoDS_Shape build11SteppedDriveShaft() {
    TopoDS_Wire w = makePolygonWireXZ({
        {0.0, 0.0}, {10.0, 0.0}, {12.0, 2.0}, {12.0, 15.0},
        {8.0, 15.0}, {8.0, 18.0}, {10.0, 18.0}, {10.0, 32.0},
        {6.0, 32.0}, {6.0, 45.0}, {0.0, 45.0}
    });
    TopoDS_Face f = BRepBuilderAPI_MakeFace(w);
    return BRepPrimAPI_MakeRevol(f, gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1))).Shape();
}

TopoDS_Shape build12TaperedPipeReducer() {
    TopoDS_Wire w = makePolygonWireXZ({
        {10.0, 0.0}, {14.0, 0.0}, {14.0, 8.0}, {8.0, 28.0},
        {8.0, 36.0}, {5.0, 36.0}, {5.0, 28.0}, {10.0, 8.0}
    });
    TopoDS_Face f = BRepBuilderAPI_MakeFace(w);
    return BRepPrimAPI_MakeRevol(f, gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1))).Shape();
}

TopoDS_Shape build13BellNozzleRevolve() {
    gp_Pnt p0(6, 0, 0), p1(11, 0, 0), p2(11, 0, 6);
    gp_Pnt p3(8, 0, 14), p4(14, 0, 28), p5(12, 0, 28);
    gp_Pnt p6(6, 0, 14), p7(6, 0, 6);
    BRepBuilderAPI_MakeWire mw;
    mw.Add(BRepBuilderAPI_MakeEdge(p0, p1));
    mw.Add(BRepBuilderAPI_MakeEdge(p1, p2));
    mw.Add(BRepBuilderAPI_MakeEdge(GC_MakeArcOfCircle(p2, gp_Pnt(9.0, 0, 10.0), p3).Value()));
    mw.Add(BRepBuilderAPI_MakeEdge(p3, p4));
    mw.Add(BRepBuilderAPI_MakeEdge(p4, p5));
    mw.Add(BRepBuilderAPI_MakeEdge(p5, p6));
    mw.Add(BRepBuilderAPI_MakeEdge(p6, p7));
    mw.Add(BRepBuilderAPI_MakeEdge(p7, p0));
    TopoDS_Face f = BRepBuilderAPI_MakeFace(mw.Wire());
    return BRepPrimAPI_MakeRevol(f, gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1))).Shape();
}

TopoDS_Shape build14VBeltPulley() {
    TopoDS_Wire w = makePolygonWireXZ({
        {5.0, 0.0}, {22.0, 0.0}, {22.0, 3.0}, {16.0, 8.0},
        {22.0, 13.0}, {22.0, 16.0}, {5.0, 16.0}
    });
    TopoDS_Face f = BRepBuilderAPI_MakeFace(w);
    return BRepPrimAPI_MakeRevol(f, gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1))).Shape();
}

TopoDS_Shape build15PartialRevolveClamp() {
    TopoDS_Wire w = makePolygonWireXZ({
        {10.0, 0.0}, {18.0, 0.0}, {18.0, 12.0}, {10.0, 12.0}
    });
    TopoDS_Face f = BRepBuilderAPI_MakeFace(w);
    return BRepPrimAPI_MakeRevol(
        f, gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), 210.0 * kPi / 180.0).Shape();
}

// ---------- Category D: Swept Elbows, Pipes & Ducts ----------

TopoDS_Shape build16ElbowPipe90Deg() {
    gp_Circ arc_circ(gp_Ax2(gp_Pnt(20, 0, 0), gp_Dir(0, 0, 1)), 20.0);
    TopoDS_Edge arc = BRepBuilderAPI_MakeEdge(arc_circ, kPi / 2.0, kPi);
    TopoDS_Wire spine = BRepBuilderAPI_MakeWire(arc);
    gp_Circ prof_circ(gp_Ax2(gp_Pnt(20, 20, 0), gp_Dir(-1, 0, 0)), 6.0);
    TopoDS_Face prof = BRepBuilderAPI_MakeFace(BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(prof_circ)));
    return BRepOffsetAPI_MakePipe(spine, prof).Shape();
}

TopoDS_Shape build17HollowElbowTube() {
    gp_Circ arc_circ(gp_Ax2(gp_Pnt(24, 0, 0), gp_Dir(0, 0, 1)), 24.0);
    TopoDS_Edge arc = BRepBuilderAPI_MakeEdge(arc_circ, kPi / 2.0, kPi);
    TopoDS_Wire spine = BRepBuilderAPI_MakeWire(arc);
    gp_Ax2 prof_ax(gp_Pnt(24, 24, 0), gp_Dir(-1, 0, 0));
    TopoDS_Face outer_f = BRepBuilderAPI_MakeFace(
        BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(gp_Circ(prof_ax, 7.0))));
    TopoDS_Face inner_f = BRepBuilderAPI_MakeFace(
        BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(gp_Circ(prof_ax, 4.5))));
    TopoDS_Shape outer = BRepOffsetAPI_MakePipe(spine, outer_f).Shape();
    // Extend inner cut slightly at ends by sweeping slightly wider arc.
    TopoDS_Edge cut_arc = BRepBuilderAPI_MakeEdge(arc_circ, kPi / 2.0 - 0.1, kPi + 0.1);
    TopoDS_Wire cut_spine = BRepBuilderAPI_MakeWire(cut_arc);
    gp_Pnt p_start(24.0 + 24.0 * std::cos(kPi / 2.0 - 0.1), 24.0 * std::sin(kPi / 2.0 - 0.1), 0.0);
    gp_Dir t_start(-std::sin(kPi / 2.0 - 0.1), std::cos(kPi / 2.0 - 0.1), 0.0);
    TopoDS_Face cut_prof = BRepBuilderAPI_MakeFace(
        BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(gp_Circ(gp_Ax2(p_start, t_start), 4.5))));
    TopoDS_Shape inner = BRepOffsetAPI_MakePipe(cut_spine, cut_prof).Shape();
    return cutShapes(outer, inner);
}

TopoDS_Shape build18SBendConduit() {
    BRepBuilderAPI_MakeWire spine_w;
    spine_w.Add(BRepBuilderAPI_MakeEdge(gp_Pnt(0, 0, 0), gp_Pnt(10, 0, 0)));
    spine_w.Add(BRepBuilderAPI_MakeEdge(
        GC_MakeArcOfCircle(gp_Pnt(10, 0, 0), gp_Pnt(10 + 12 * std::sin(kPi / 4), 12 - 12 * std::cos(kPi / 4), 0), gp_Pnt(22, 12, 0)).Value()));
    spine_w.Add(BRepBuilderAPI_MakeEdge(
        GC_MakeArcOfCircle(gp_Pnt(22, 12, 0), gp_Pnt(34 - 12 * std::sin(kPi / 4), 12 + 12 * std::cos(kPi / 4), 0), gp_Pnt(34, 24, 0)).Value()));
    spine_w.Add(BRepBuilderAPI_MakeEdge(gp_Pnt(34, 24, 0), gp_Pnt(44, 24, 0)));
    gp_Circ prof_c(gp_Ax2(gp_Pnt(0, 0, 0), gp_Dir(1, 0, 0)), 3.0);
    TopoDS_Face prof = BRepBuilderAPI_MakeFace(BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(prof_c)));
    return BRepOffsetAPI_MakePipe(spine_w.Wire(), prof).Shape();
}

TopoDS_Shape build19RectSweepElbow() {
    gp_Circ arc_circ(gp_Ax2(gp_Pnt(22, 0, 0), gp_Dir(0, 0, 1)), 22.0);
    TopoDS_Wire spine = BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(arc_circ, kPi / 2.0, kPi));
    BRepBuilderAPI_MakeWire rw;
    rw.Add(BRepBuilderAPI_MakeEdge(gp_Pnt(22, 17, -4), gp_Pnt(22, 27, -4)));
    rw.Add(BRepBuilderAPI_MakeEdge(gp_Pnt(22, 27, -4), gp_Pnt(22, 27, 4)));
    rw.Add(BRepBuilderAPI_MakeEdge(gp_Pnt(22, 27, 4), gp_Pnt(22, 17, 4)));
    rw.Add(BRepBuilderAPI_MakeEdge(gp_Pnt(22, 17, 4), gp_Pnt(22, 17, -4)));
    TopoDS_Face prof = BRepBuilderAPI_MakeFace(rw.Wire());
    return BRepOffsetAPI_MakePipe(spine, prof).Shape();
}

TopoDS_Shape build20SplineSweptHandle() {
    TColgp_Array1OfPnt pts(1, 4);
    pts.SetValue(1, gp_Pnt(0, 0, 0));
    pts.SetValue(2, gp_Pnt(14, 0, 10));
    pts.SetValue(3, gp_Pnt(32, 6, 12));
    pts.SetValue(4, gp_Pnt(46, 0, 0));
    Handle(Geom_BSplineCurve) curve = GeomAPI_PointsToBSpline(pts, 3, 3).Curve();
    gp_Pnt p0;
    gp_Vec d1;
    curve->D1(curve->FirstParameter(), p0, d1);
    TopoDS_Wire spine = BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(curve));
    TopoDS_Wire prof_w = BRepBuilderAPI_MakeWire(
        BRepBuilderAPI_MakeEdge(gp_Circ(gp_Ax2(p0, gp_Dir(d1)), 3.2)));
    BRepOffsetAPI_MakePipeShell ps(spine);
    ps.Add(prof_w);
    ps.Build();
    if (!ps.IsDone()) throw std::runtime_error("20 MakePipeShell failed");
    ps.MakeSolid();
    return ps.Shape();
}

// ---------- Category E: Thin-Walled Shells & Pockets ----------

TopoDS_Shape build21ShelledBoxEnclosure() {
    TopoDS_Shape box = makeBox(-22, -16, 0, 44, 32, 18);
    TopTools_ListOfShape rem;
    for (TopExp_Explorer it(box, TopAbs_FACE); it.More(); it.Next()) {
        const TopoDS_Face& f = TopoDS::Face(it.Current());
        if (std::abs(faceCenter(f).Z() - 18.0) < 1e-4) rem.Append(f);
    }
    BRepOffsetAPI_MakeThickSolid ts;
    ts.MakeThickSolidByJoin(box, rem, -2.5, 1e-4);
    if (!ts.IsDone()) throw std::runtime_error("21 MakeThickSolid failed");
    return ts.Shape();
}

TopoDS_Shape build22ShelledFilletedCup() {
    TopoDS_Shape box = makeBox(-18, -14, 0, 36, 28, 20);
    BRepFilletAPI_MakeFillet mf(box);
    for (TopExp_Explorer it(box, TopAbs_EDGE); it.More(); it.Next()) {
        const TopoDS_Edge& e = TopoDS::Edge(it.Current());
        auto [p1, p2] = edgeEndpoints(e);
        if (std::abs(p1.X() - p2.X()) < 1e-5 && std::abs(p1.Y() - p2.Y()) < 1e-5) {
            mf.Add(5.0, e);
        }
    }
    mf.Build();
    TopoDS_Shape filleted = mf.Shape();
    TopTools_ListOfShape rem;
    for (TopExp_Explorer it(filleted, TopAbs_FACE); it.More(); it.Next()) {
        const TopoDS_Face& f = TopoDS::Face(it.Current());
        if (std::abs(faceCenter(f).Z() - 20.0) < 1e-4) rem.Append(f);
    }
    BRepOffsetAPI_MakeThickSolid ts;
    ts.MakeThickSolidByJoin(filleted, rem, -2.0, 1e-4);
    if (!ts.IsDone()) throw std::runtime_error("22 MakeThickSolid failed");
    return ts.Shape();
}

TopoDS_Shape build23PocketedCncPlate() {
    TopoDS_Shape plate = makeBox(-28, -20, 0, 56, 40, 12);
    TopoDS_Shape pocket = makeBox(-18, -12, 4, 36, 24, 12);
    BRepFilletAPI_MakeFillet mf(pocket);
    for (TopExp_Explorer it(pocket, TopAbs_EDGE); it.More(); it.Next()) {
        const TopoDS_Edge& e = TopoDS::Edge(it.Current());
        auto [p1, p2] = edgeEndpoints(e);
        if (std::abs(p1.X() - p2.X()) < 1e-5 && std::abs(p1.Y() - p2.Y()) < 1e-5) {
            mf.Add(4.0, e);
        }
    }
    mf.Build();
    TopoDS_Shape s = cutShapes(plate, mf.Shape());
    for (double x : {-23.0, 23.0}) {
        for (double y : {-15.0, 15.0}) {
            s = cutShapes(s, makeCylZ(x, y, -2, 2.2, 16.0));
        }
    }
    return s;
}

TopoDS_Shape build24CylindricalCupShell() {
    TopoDS_Shape cyl = makeCylZ(0, 0, 0, 18.0, 26.0);
    TopTools_ListOfShape rem;
    for (TopExp_Explorer it(cyl, TopAbs_FACE); it.More(); it.Next()) {
        const TopoDS_Face& f = TopoDS::Face(it.Current());
        if (std::abs(faceCenter(f).Z() - 26.0) < 1e-4) rem.Append(f);
    }
    BRepOffsetAPI_MakeThickSolid ts;
    ts.MakeThickSolidByJoin(cyl, rem, -2.5, 1e-4);
    if (!ts.IsDone()) throw std::runtime_error("24 MakeThickSolid failed");
    return ts.Shape();
}

TopoDS_Shape build25TwinBayChassis() {
    TopoDS_Shape outer = makeBox(-30, -18, 0, 60, 36, 16);
    TopoDS_Shape bay1 = makeBox(-26, -14, 3, 24, 28, 16);
    TopoDS_Shape bay2 = makeBox(2, -14, 3, 24, 28, 16);
    TopoDS_Shape s = cutShapes(outer, bay1);
    s = cutShapes(s, bay2);
    return s;
}

// ---------- Category F: Complex Free-Form / Trimmed NURBS & Lofts ----------

TopoDS_Shape build26LoftedSquareToCircle() {
    BRepOffsetAPI_ThruSections loft(true, true);
    loft.AddWire(makePolygonWireXY({{-14, -14}, {14, -14}, {14, 14}, {-14, 14}}, 0.0));
    gp_Circ c(gp_Ax2(gp_Pnt(0, 0, 28), gp_Dir(0, 0, 1)), 10.0);
    loft.AddWire(BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(c)));
    loft.Build();
    if (!loft.IsDone()) throw std::runtime_error("26 loft failed");
    return loft.Shape();
}

TopoDS_Shape build27LoftedTwistedBlade() {
    BRepOffsetAPI_ThruSections loft(true, false);
    for (int k = 0; k < 3; ++k) {
        const double z = k * 16.0;
        const double ang = k * 20.0 * kPi / 180.0;
        const double a = 14.0 - k * 2.0;
        const double b = 4.0 - k * 0.5;
        gp_Ax2 ax(gp_Pnt(0, 0, z), gp_Dir(0, 0, 1), gp_Dir(std::cos(ang), std::sin(ang), 0));
        gp_Elips el(ax, a, b);
        loft.AddWire(BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(el)));
    }
    loft.Build();
    if (!loft.IsDone()) throw std::runtime_error("27 twisted loft failed");
    return loft.Shape();
}

TopoDS_Shape makeNurbsDomeSolid(double half_x, double half_y, double base_z, double dome_h) {
    TColgp_Array2OfPnt grid(1, 5, 1, 5);
    for (int i = 1; i <= 5; ++i) {
        const double u = -1.0 + 2.0 * (i - 1) / 4.0;
        for (int j = 1; j <= 5; ++j) {
            const double v = -1.0 + 2.0 * (j - 1) / 4.0;
            const double x = u * (half_x + 4.0);
            const double y = v * (half_y + 4.0);
            const double z = base_z + dome_h * (1.0 - 0.35 * u * u) * (1.0 - 0.35 * v * v);
            grid.SetValue(i, j, gp_Pnt(x, y, z));
        }
    }
    Handle(Geom_BSplineSurface) surf = GeomAPI_PointsToBSplineSurface(grid, 3, 3).Surface();
    TopoDS_Face top_face = BRepBuilderAPI_MakeFace(surf, 1e-6);
    TopoDS_Shape cap_prism = BRepPrimAPI_MakePrism(top_face, gp_Vec(0, 0, -base_z - dome_h - 4.0)).Shape();
    TopoDS_Shape box = makeBox(-half_x, -half_y, 0.0, 2.0 * half_x, 2.0 * half_y, base_z + dome_h + 4.0);
    return commonShapes(box, cap_prism);
}

TopoDS_Shape build28NurbsDomeCapSolid() {
    return makeNurbsDomeSolid(16.0, 12.0, 10.0, 6.0);
}

TopoDS_Shape build29BoredNurbsCapBlock() {
    TopoDS_Shape s = makeNurbsDomeSolid(18.0, 14.0, 10.0, 5.0);
    return cutShapes(s, makeCylZ(0, 0, -2.0, 4.5, 24.0));
}

TopoDS_Shape build30SweptEllipticalDuct() {
    gp_Elips e0(gp_Ax2(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), 16.0, 9.0);
    TopoDS_Face f = BRepBuilderAPI_MakeFace(BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(e0)));
    TopoDS_Shape outer = BRepPrimAPI_MakePrism(f, gp_Vec(0, 0, 22.0)).Shape();
    gp_Elips e1(gp_Ax2(gp_Pnt(0, 0, -2), gp_Dir(0, 0, 1)), 12.0, 6.0);
    TopoDS_Face fi = BRepBuilderAPI_MakeFace(BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(e1)));
    TopoDS_Shape inner = BRepPrimAPI_MakePrism(fi, gp_Vec(0, 0, 26.0)).Shape();
    return cutShapes(outer, inner);
}

// ---------- Category G: Intersections, Periodic Seams & Singular Poles ----------

TopoDS_Shape build31TeePipeJunction() {
    TopoDS_Shape main_pipe = makeCylinder(gp_Ax2(gp_Pnt(-24, 0, 0), gp_Dir(1, 0, 0)), 10.0, 48.0);
    TopoDS_Shape branch = makeCylZ(0, 0, 0, 10.0, 24.0);
    return fuseShapes(main_pipe, branch);
}

TopoDS_Shape build32UnequalCrossCylinders() {
    TopoDS_Shape main_cyl = makeCylinder(gp_Ax2(gp_Pnt(-22, 0, 0), gp_Dir(1, 0, 0)), 12.0, 44.0);
    TopoDS_Shape branch = makeCylZ(0, 0, -16, 7.0, 32.0);
    TopoDS_Shape s = fuseShapes(main_cyl, branch);
    s = cutShapes(s, makeCylinder(gp_Ax2(gp_Pnt(-25, 0, 0), gp_Dir(1, 0, 0)), 6.0, 50.0));
    return s;
}

TopoDS_Shape build33SphereWithBore() {
    TopoDS_Shape sph = BRepPrimAPI_MakeSphere(gp_Pnt(0, 0, 0), 16.0).Shape();
    return cutShapes(sph, makeCylZ(4.0, 0, -20.0, 5.0, 40.0));
}

TopoDS_Shape build34TorusMiterCut() {
    TopoDS_Shape tor = BRepPrimAPI_MakeTorus(gp_Ax2(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), 18.0, 5.0).Shape();
    gp_Trsf rot;
    rot.SetRotation(gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), 15.0 * kPi / 180.0);
    TopoDS_Shape cutter = BRepBuilderAPI_Transform(makeBox(6.0, -35.0, -15.0, 35.0, 70.0, 30.0), rot, true).Shape();
    return cutShapes(tor, cutter);
}

TopoDS_Shape build35ConeObliqueCut() {
    TopoDS_Shape cone = BRepPrimAPI_MakeCone(gp_Ax2(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), 14.0, 0.0, 28.0).Shape();
    gp_Trsf rot;
    rot.SetRotation(gp_Ax1(gp_Pnt(0, 0, 14), gp_Dir(0, 1, 0)), 22.0 * kPi / 180.0);
    TopoDS_Shape cutter = BRepBuilderAPI_Transform(makeBox(-30, -30, 16.0, 60, 60, 30), rot, true).Shape();
    return cutShapes(cone, cutter);
}

// ---------- Category H: Mixed Units & STEP Schema Dialects ----------

TopoDS_Shape build36InchBracket() {
    // 2 in x 1 in x 0.5 in bracket in mm (50.8 x 25.4 x 12.7) with 0.375 in bore.
    TopoDS_Shape s = makeBox(0, 0, 0, 50.8, 25.4, 12.7);
    s = fuseShapes(s, makeBox(0, 0, 0, 12.7, 25.4, 38.1));
    s = cutShapes(s, makeCylZ(31.75, 12.7, -2.0, 4.7625, 18.0));
    return s;
}

TopoDS_Shape build37MetreBeam() {
    // Structural I-beam: 120 x 160 x 250 mm exported in METRE.
    TopoDS_Wire w = makePolygonWireXY({
        {-60, -80}, {60, -80}, {60, -64}, {10, -64},
        {10, 64}, {60, 64}, {60, 80}, {-60, 80},
        {-60, 64}, {-10, 64}, {-10, -64}, {-60, -64}
    }, 0.0);
    return BRepPrimAPI_MakePrism(BRepBuilderAPI_MakeFace(w), gp_Vec(0, 0, 250.0)).Shape();
}

TopoDS_Shape build38CmFlangeAp203() {
    TopoDS_Shape s = makeCylZ(0, 0, 0, 40.0, 12.0);
    s = cutShapes(s, makeCylZ(0, 0, -2, 16.0, 16.0));
    for (int i = 0; i < 3; ++i) {
        const double a = i * (2.0 * kPi / 3.0);
        s = cutShapes(s, makeCylZ(28.0 * std::cos(a), 28.0 * std::sin(a), -2, 4.0, 16.0));
    }
    return s;
}

TopoDS_Shape build39InchFilletedBlockAp242() {
    TopoDS_Shape b = makeBox(-25.4, -19.05, 0, 50.8, 38.1, 19.05);
    BRepFilletAPI_MakeFillet mf(b);
    for (TopExp_Explorer it(b, TopAbs_EDGE); it.More(); it.Next()) {
        const TopoDS_Edge& e = TopoDS::Edge(it.Current());
        auto [p1, p2] = edgeEndpoints(e);
        if (std::abs(p1.X() - p2.X()) < 1e-5 && std::abs(p1.Y() - p2.Y()) < 1e-5) {
            mf.Add(6.35, e);
        }
    }
    mf.Build();
    return cutShapes(mf.Shape(), makeCylZ(0, 0, -2, 6.35, 24.0));
}

TopoDS_Shape build40MmManifoldAp203() {
    TopoDS_Shape s = makeBox(-25, -15, 0, 50, 30, 20);
    s = cutShapes(s, makeCylZ(-12, 0, -2, 4.0, 24.0));
    s = cutShapes(s, makeCylZ(12, 0, -2, 4.0, 24.0));
    s = cutShapes(s, makeCylinder(gp_Ax2(gp_Pnt(-28, 0, 10), gp_Dir(1, 0, 0)), 3.0, 56.0));
    return s;
}

// ---------- Category J: Industrial Real-World Composite Parts ----------

TopoDS_Shape build46ClevisYoke() {
    TopoDS_Shape body = makeBox(-18, -14, 0, 36, 28, 34);
    body = cutShapes(body, makeBox(-22, -7, 12, 44, 14, 26));
    TopoDS_Shape ear_trim = makeCylinder(gp_Ax2(gp_Pnt(0, -20, 24), gp_Dir(0, 1, 0)), 14.0, 40.0);
    TopoDS_Shape lower = makeBox(-18, -14, 0, 36, 28, 24);
    TopoDS_Shape envelope = fuseShapes(lower, ear_trim);
    TopoDS_Shape s = commonShapes(body, envelope);
    s = fuseShapes(s, makeCylZ(0, 0, -14, 9.0, 16.0));
    s = cutShapes(s, makeCylinder(gp_Ax2(gp_Pnt(0, -20, 24), gp_Dir(0, 1, 0)), 5.0, 40.0));
    return s;
}

TopoDS_Shape build47PillowBlockBearing() {
    TopoDS_Shape foot = makeBox(-38, -12, 0, 76, 24, 10);
    TopoDS_Shape arch = makeBox(-18, -12, 10, 36, 24, 14);
    TopoDS_Shape cap = makeCylinder(gp_Ax2(gp_Pnt(0, -12, 24), gp_Dir(0, 1, 0)), 18.0, 24.0);
    TopoDS_Shape s = fuseShapes(fuseShapes(foot, arch), cap);
    s = cutShapes(s, makeCylinder(gp_Ax2(gp_Pnt(0, -16, 24), gp_Dir(0, 1, 0)), 10.0, 32.0));
    s = cutShapes(s, makeCylZ(-28, 0, -2, 4.0, 14.0));
    s = cutShapes(s, makeCylZ(28, 0, -2, 4.0, 14.0));
    return s;
}

TopoDS_Shape build48ValveBodyThreePort() {
    TopoDS_Shape body = makeCylinder(gp_Ax2(gp_Pnt(-24, 0, 0), gp_Dir(1, 0, 0)), 11.0, 48.0);
    body = fuseShapes(body, makeCylZ(0, 0, 0, 11.0, 24.0));
    body = fuseShapes(body, makeCylinder(gp_Ax2(gp_Pnt(-24, 0, 0), gp_Dir(1, 0, 0)), 18.0, 6.0));
    body = fuseShapes(body, makeCylinder(gp_Ax2(gp_Pnt(18, 0, 0), gp_Dir(1, 0, 0)), 18.0, 6.0));
    body = fuseShapes(body, makeCylZ(0, 0, 18, 18.0, 6.0));
    body = cutShapes(body, makeCylinder(gp_Ax2(gp_Pnt(-28, 0, 0), gp_Dir(1, 0, 0)), 6.5, 56.0));
    body = cutShapes(body, makeCylZ(0, 0, 0, 6.5, 28.0));
    return body;
}

TopoDS_Shape build49HeatSinkFinned() {
    TopoDS_Shape s = makeBox(-26, -20, 0, 52, 40, 5);
    for (int i = 0; i < 5; ++i) {
        const double x = -22.0 + i * 10.0;
        s = fuseShapes(s, makeBox(x, -20, 5, 4.0, 40, 18));
    }
    s = cutShapes(s, makeCylZ(-17, 0, -2, 2.2, 10.0));
    s = cutShapes(s, makeCylZ(17, 0, -2, 2.2, 10.0));
    return s;
}

TopoDS_Shape build50GearboxCoverPlate() {
    TopoDS_Shape plate = makeBox(-30, -24, 0, 60, 48, 6);
    BRepFilletAPI_MakeFillet mf(plate);
    for (TopExp_Explorer it(plate, TopAbs_EDGE); it.More(); it.Next()) {
        const TopoDS_Edge& e = TopoDS::Edge(it.Current());
        auto [p1, p2] = edgeEndpoints(e);
        if (std::abs(p1.X() - p2.X()) < 1e-5 && std::abs(p1.Y() - p2.Y()) < 1e-5) {
            mf.Add(6.0, e);
        }
    }
    mf.Build();
    TopoDS_Shape s = mf.Shape();
    s = fuseShapes(s, makeCylZ(0, 0, 6, 14.0, 10.0));
    s = fuseShapes(s, makeBox(-26, -2.5, 6, 52, 5, 6));
    s = cutShapes(s, makeCylZ(0, 0, -2, 8.0, 22.0));
    for (double x : {-22.0, 22.0}) {
        for (double y : {-16.0, 16.0}) {
            s = cutShapes(s, makeCylZ(x, y, -2, 2.5, 12.0));
        }
    }
    return s;
}

std::string jsonEscape(const std::string& s) {
    std::string out;
    out.reserve(s.size() + 2);
    out.push_back('"');
    for (char c : s) {
        if (c == '"' || c == '\\') out.push_back('\\');
        out.push_back(c);
    }
    out.push_back('"');
    return out;
}

}  // namespace

int main(int argc, char** argv) {
    if (argc != 2) {
        std::cerr << "usage: wild-step-gen <output_dir>\n";
        return 2;
    }
    const fs::path out_dir(argv[1]);
    fs::create_directories(out_dir);

    std::vector<CaseRecord> records;

    auto emitSingle = [&](const std::string& id,
                          const std::string& file,
                          const std::string& category,
                          const std::string& schema,
                          const std::string& unit,
                          const std::string& desc,
                          const TopoDS_Shape& shape) {
        const ShapeStats st = measureShape(shape);
        writeSingleStep(out_dir, file, shape, schema, unit);
        records.push_back(CaseRecord{
            id, file, category, schema, unit, false,
            st.solids, st.faces, st.volume, st.area, desc
        });
        std::cout << "[OK] " << id << " (" << file << ") solids=" << st.solids
                  << " faces=" << st.faces << " vol=" << std::fixed << std::setprecision(3)
                  << st.volume << " mm^3\n";
    };

    // Category A (01-05)
    emitSingle("W01", "01_bolted_pipe_flange.step", "flanges_plates", "AP214IS", "MM",
               "Circular pipe flange with raised hub, central bore, and 4 bolt-circle holes",
               build01BoltedPipeFlange());
    emitSingle("W02", "02_mounting_plate_counterbored.step", "flanges_plates", "AP214IS", "MM",
               "Rectangular mounting plate with two stepped counterbored through-holes",
               build02MountingPlateCounterbored());
    emitSingle("W03", "03_slotted_bracket_plate.step", "flanges_plates", "AP214IS", "MM",
               "Obround bracket plate with curved tangent ends and inner obround slot",
               build03SlottedBracketPlate());
    emitSingle("W04", "04_eccentric_ring_hub.step", "flanges_plates", "AP214IS", "MM",
               "Eccentric cylindrical hub with off-center bore and rectangular keyway",
               build04EccentricRingHub());
    emitSingle("W05", "05_hex_flange_nut.step", "flanges_plates", "AP214IS", "MM",
               "Hexagonal flange nut with conical top bevel and central bore",
               build05HexFlangeNut());

    // Category B (06-10)
    emitSingle("W06", "06_filleted_enclosure_block.step", "housings_fillets", "AP214IS", "MM",
               "Rectangular enclosure block with R4 vertical fillets and R2 top perimeter blends",
               build06FilletedEnclosureBlock());
    emitSingle("W07", "07_ribbed_motor_housing.step", "housings_fillets", "AP214IS", "MM",
               "Motor housing flange with raised boss, opposing stiffener ribs, and through-bore",
               build07RibbedMotorHousing());
    emitSingle("W08", "08_filleted_l_bracket.step", "housings_fillets", "AP214IS", "MM",
               "L-bracket with concave inner root fillet and mounting hole",
               build08FilletedLBracket());
    emitSingle("W09", "09_chamfered_manifold_block.step", "housings_fillets", "AP214IS", "MM",
               "Top-chamfered manifold block with intersecting perpendicular cross-bores",
               build09ChamferedManifoldBlock());
    emitSingle("W10", "10_variable_fillet_lug.step", "housings_fillets", "AP214IS", "MM",
               "Mounting lug with variable-radius (R1.5->R4.5) B-spline blend edges and through-bore",
               build10VariableFilletLug());

    // Category C (11-15)
    emitSingle("W11", "11_stepped_drive_shaft.step", "revolved_turned", "AP214IS", "MM",
               "Multi-diameter revolved drive shaft with bevelled nose and undercut groove",
               build11SteppedDriveShaft());
    emitSingle("W12", "12_tapered_pipe_reducer.step", "revolved_turned", "AP214IS", "MM",
               "Axisymmetric conical pipe reducer with end collars and axial passage",
               build12TaperedPipeReducer());
    emitSingle("W13", "13_bell_nozzle_revolve.step", "revolved_turned", "AP214IS", "MM",
               "Revolved bell nozzle combining cylindrical, toroidal throat, and conical walls",
               build13BellNozzleRevolve());
    emitSingle("W14", "14_v_belt_pulley.step", "revolved_turned", "AP214IS", "MM",
               "Revolved V-groove pulley with conical belt groove and central bore",
               build14VBeltPulley());
    emitSingle("W15", "15_partial_revolve_clamp.step", "revolved_turned", "AP214IS", "MM",
               "210-degree partial-angle revolved C-clamp ring with planar end caps",
               build15PartialRevolveClamp());

    // Category D (16-20)
    emitSingle("W16", "16_elbow_pipe_90deg.step", "swept_pipes", "AP214IS", "MM",
               "90-degree swept circular pipe elbow with toroidal wall and planar ends",
               build16ElbowPipe90Deg());
    emitSingle("W17", "17_hollow_elbow_tube.step", "swept_pipes", "AP214IS", "MM",
               "Hollow 90-degree swept elbow tube with concentric inner and outer toroidal walls",
               build17HollowElbowTube());
    emitSingle("W18", "18_s_bend_conduit.step", "swept_pipes", "AP214IS", "MM",
               "S-shaped double-bend swept circular conduit with tangent transitions",
               build18SBendConduit());
    emitSingle("W19", "19_rect_sweep_elbow.step", "swept_pipes", "AP214IS", "MM",
               "90-degree swept rectangular duct elbow along circular arc spine",
               build19RectSweepElbow());
    emitSingle("W20", "20_spline_swept_handle.step", "swept_pipes", "AP214IS", "MM",
               "Circular section swept along a 3D cubic B-spline spine via PipeShell",
               build20SplineSweptHandle());

    // Category E (21-25)
    emitSingle("W21", "21_shelled_box_enclosure.step", "thin_shells_pockets", "AP214IS", "MM",
               "Open-top thin-walled rectangular box shelled via MakeThickSolid",
               build21ShelledBoxEnclosure());
    emitSingle("W22", "22_shelled_filleted_cup.step", "thin_shells_pockets", "AP214IS", "MM",
               "Filleted box hollowed into thin-walled cup via MakeThickSolid",
               build22ShelledFilletedCup());
    emitSingle("W23", "23_pocketed_cnc_plate.step", "thin_shells_pockets", "AP214IS", "MM",
               "CNC plate with filleted blind pocket and 4 corner mounting holes",
               build23PocketedCncPlate());
    emitSingle("W24", "24_cylindrical_cup_shell.step", "thin_shells_pockets", "AP214IS", "MM",
               "Cylindrical cup hollowed via MakeThickSolid",
               build24CylindricalCupShell());
    emitSingle("W25", "25_twin_bay_chassis.step", "thin_shells_pockets", "AP214IS", "MM",
               "Twin-bay machined chassis enclosure with center divider wall",
               build25TwinBayChassis());

    // Category F (26-30)
    emitSingle("W26", "26_lofted_square_to_circle.step", "freeform_nurbs_lofts", "AP214IS", "MM",
               "Square-to-circle duct transition lofted via ThruSections",
               build26LoftedSquareToCircle());
    emitSingle("W27", "27_lofted_twisted_blade.step", "freeform_nurbs_lofts", "AP214IS", "MM",
               "Three-section twisted elliptical blade lofted into smooth NURBS walls",
               build27LoftedTwistedBlade());
    emitSingle("W28", "28_nurbs_dome_cap_solid.step", "freeform_nurbs_lofts", "AP214IS", "MM",
               "Rectangular block capped by a trimmed bicubic B-spline dome surface",
               build28NurbsDomeCapSolid());
    emitSingle("W29", "29_bored_nurbs_cap_block.step", "freeform_nurbs_lofts", "AP214IS", "MM",
               "Bicubic B-spline dome-capped block pierced by a central cylindrical bore",
               build29BoredNurbsCapBlock());
    emitSingle("W30", "30_swept_elliptical_duct.step", "freeform_nurbs_lofts", "AP214IS", "MM",
               "Hollow extruded elliptical duct with concentric inner and outer elliptical walls",
               build30SweptEllipticalDuct());

    // Category G (31-35)
    emitSingle("W31", "31_tee_pipe_junction.step", "intersections_seams", "AP214IS", "MM",
               "Equal-diameter perpendicular cylinder T-junction with quartic intersection curves",
               build31TeePipeJunction());
    emitSingle("W32", "32_unequal_cross_cylinders.step", "intersections_seams", "AP214IS", "MM",
               "Unequal-diameter perpendicular cross cylinders with axial through-bore",
               build32UnequalCrossCylinders());
    emitSingle("W33", "33_sphere_with_bore.step", "intersections_seams", "AP214IS", "MM",
               "Sphere pierced by an off-axis cylindrical through-bore (poles + periodic seam)",
               build33SphereWithBore());
    emitSingle("W34", "34_torus_miter_cut.step", "intersections_seams", "AP214IS", "MM",
               "Full torus trimmed by a 15-degree vertical cut plane across its periodic seam",
               build34TorusMiterCut());
    emitSingle("W35", "35_cone_oblique_cut.step", "intersections_seams", "AP214IS", "MM",
               "Pointed cone trimmed by an oblique plane producing an elliptical section",
               build35ConeObliqueCut());

    // Category H (36-40)
    emitSingle("W36", "36_inch_bracket_ap214.step", "units_schemas", "AP214IS", "IN",
               "L-bracket with bore exported in INCH (CONVERSION_BASED_UNIT, AP214)",
               build36InchBracket());
    emitSingle("W37", "37_metre_beam_ap214.step", "units_schemas", "AP214IS", "M",
               "Structural I-beam extrusion exported in METRE (SI_UNIT, AP214)",
               build37MetreBeam());
    emitSingle("W38", "38_cm_flange_ap203.step", "units_schemas", "AP203", "CM",
               "3-bolt circular flange exported in CENTIMETRE using AP203 schema",
               build38CmFlangeAp203());
    emitSingle("W39", "39_inch_filleted_block_ap242.step", "units_schemas", "AP242DIS", "IN",
               "Filleted block with bore exported in INCH using AP242DIS schema",
               build39InchFilletedBlockAp242());
    emitSingle("W40", "40_mm_manifold_ap203.step", "units_schemas", "AP203", "MM",
               "Cross-drilled manifold block exported in MM using AP203 schema",
               build40MmManifoldAp203());

    // Category I (41-45): Multi-Body & Nested Assemblies via XCAF
    auto emitAssembly = [&](const std::string& id,
                            const std::string& file,
                            const std::string& schema,
                            const std::string& unit,
                            const std::string& desc,
                            const Handle(TDocStd_Document)& doc,
                            const std::vector<TopoDS_Shape>& world_solids) {
        int total_solids = 0;
        int total_faces = 0;
        double total_vol = 0.0;
        double total_area = 0.0;
        for (const auto& s : world_solids) {
            const ShapeStats st = measureShape(s);
            total_solids += st.solids;
            total_faces += st.faces;
            total_vol += st.volume;
            total_area += st.area;
        }
        writeXcafStep(out_dir, file, doc, schema, unit);
        records.push_back(CaseRecord{
            id, file, "assemblies", schema, unit, true,
            total_solids, total_faces, total_vol, total_area, desc
        });
        std::cout << "[OK] " << id << " (" << file << ") assembly solids=" << total_solids
                  << " faces=" << total_faces << " vol=" << std::fixed << std::setprecision(3)
                  << total_vol << " mm^3\n";
    };

    // W41: Two offset/rotated plates sharing one product definition
    {
        auto doc = newXcafDoc();
        auto st = XCAFDoc_DocumentTool::ShapeTool(doc->Main());
        TopoDS_Shape plate = makeBox(0, 0, 0, 24, 14, 6);
        TDF_Label root = st->NewShape();
        setLabelName(root, "TwoPlatesAsm");
        TDF_Label def_plate = st->AddShape(plate, false);
        setLabelName(def_plate, "PlateDef");
        gp_Trsf t1;
        t1.SetTranslation(gp_Vec(0, 0, 0));
        gp_Trsf t2;
        t2.SetRotation(gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), 30.0 * kPi / 180.0);
        gp_Trsf t2_tr;
        t2_tr.SetTranslation(gp_Vec(32, 10, 0));
        t2 = t2_tr * t2;
        setLabelName(st->AddComponent(root, def_plate, TopLoc_Location(t1)), "Plate_1");
        setLabelName(st->AddComponent(root, def_plate, TopLoc_Location(t2)), "Plate_2");
        st->UpdateAssemblies();
        emitAssembly("W41", "41_asm_two_plates_offset.step", "AP214IS", "MM",
                     "XCAF assembly placing two instances of a plate with translation + 30-deg Z rotation",
                     doc, {plate, BRepBuilderAPI_Transform(plate, t2, true).Shape()});
    }

    // W42: Stepped shaft + separate collar positioned coaxially
    {
        auto doc = newXcafDoc();
        auto st = XCAFDoc_DocumentTool::ShapeTool(doc->Main());
        TopoDS_Shape shaft = makeCylZ(0, 0, 0, 6.0, 40.0);
        TopoDS_Shape collar = cutShapes(makeCylZ(0, 0, 0, 12.0, 10.0), makeCylZ(0, 0, -2, 6.2, 14.0));
        TDF_Label root = st->NewShape();
        setLabelName(root, "ShaftCollarAsm");
        TDF_Label l_shaft = st->AddShape(shaft, false);
        TDF_Label l_collar = st->AddShape(collar, false);
        setLabelName(l_shaft, "Shaft");
        setLabelName(l_collar, "Collar");
        gp_Trsf tc;
        tc.SetTranslation(gp_Vec(0, 0, 15.0));
        setLabelName(st->AddComponent(root, l_shaft, TopLoc_Location()), "Shaft_1");
        setLabelName(st->AddComponent(root, l_collar, TopLoc_Location(tc)), "Collar_1");
        st->UpdateAssemblies();
        emitAssembly("W42", "42_asm_shaft_and_collar.step", "AP214IS", "MM",
                     "XCAF 2-part coaxial assembly of cylindrical shaft and slip-on collar",
                     doc, {shaft, translateShape(collar, 0, 0, 15.0)});
    }

    // W43: Flange plate + 2 instanced bolts
    {
        auto doc = newXcafDoc();
        auto st = XCAFDoc_DocumentTool::ShapeTool(doc->Main());
        TopoDS_Shape flange = cutShapes(
            cutShapes(makeBox(-24, -12, 0, 48, 24, 8), makeCylZ(-14, 0, -2, 3.2, 12)),
            makeCylZ(14, 0, -2, 3.2, 12));
        TopoDS_Shape bolt = fuseShapes(makeCylZ(0, 0, 8, 5.5, 4.0), makeCylZ(0, 0, -4, 3.0, 12.0));
        TDF_Label root = st->NewShape();
        setLabelName(root, "FlangeBoltsAsm");
        TDF_Label l_flange = st->AddShape(flange, false);
        TDF_Label l_bolt = st->AddShape(bolt, false);
        setLabelName(l_flange, "FlangePlate");
        setLabelName(l_bolt, "Bolt");
        gp_Trsf b1, b2;
        b1.SetTranslation(gp_Vec(-14, 0, 0));
        b2.SetTranslation(gp_Vec(14, 0, 0));
        setLabelName(st->AddComponent(root, l_flange, TopLoc_Location()), "Flange_1");
        setLabelName(st->AddComponent(root, l_bolt, TopLoc_Location(b1)), "Bolt_L");
        setLabelName(st->AddComponent(root, l_bolt, TopLoc_Location(b2)), "Bolt_R");
        st->UpdateAssemblies();
        emitAssembly("W43", "43_asm_flange_bolt_pair.step", "AP214IS", "MM",
                     "XCAF 3-instance assembly: 2-hole flange plate plus 2 instanced shoulder bolts",
                     doc, {flange, translateShape(bolt, -14, 0, 0), translateShape(bolt, 14, 0, 0)});
    }

    // W44: 2-level nested subassembly
    {
        auto doc = newXcafDoc();
        auto st = XCAFDoc_DocumentTool::ShapeTool(doc->Main());
        TopoDS_Shape block = makeBox(0, 0, 0, 12, 10, 6);
        TopoDS_Shape pin = makeCylZ(6, 5, 6, 2.5, 8.0);
        TDF_Label l_block = st->AddShape(block, false);
        TDF_Label l_pin = st->AddShape(pin, false);
        setLabelName(l_block, "SubBlock");
        setLabelName(l_pin, "SubPin");

        TDF_Label sub = st->NewShape();
        setLabelName(sub, "PinnedBlockSub");
        setLabelName(st->AddComponent(sub, l_block, TopLoc_Location()), "Block_1");
        setLabelName(st->AddComponent(sub, l_pin, TopLoc_Location()), "Pin_1");

        TDF_Label root = st->NewShape();
        setLabelName(root, "NestedRootAsm");
        gp_Trsf t_a, t_b;
        t_a.SetTranslation(gp_Vec(0, 0, 0));
        t_b.SetTranslation(gp_Vec(25, 0, 0));
        setLabelName(st->AddComponent(root, sub, TopLoc_Location(t_a)), "Sub_A");
        setLabelName(st->AddComponent(root, sub, TopLoc_Location(t_b)), "Sub_B");
        st->UpdateAssemblies();
        emitAssembly("W44", "44_asm_nested_subassembly.step", "AP214IS", "MM",
                     "Two-level nested XCAF assembly placing two subassemblies (4 solid instances total)",
                     doc, {block, pin, translateShape(block, 25, 0, 0), translateShape(pin, 25, 0, 0)});
    }

    // W45: Multi-body assembly exported in INCH
    {
        auto doc = newXcafDoc();
        auto st = XCAFDoc_DocumentTool::ShapeTool(doc->Main());
        TopoDS_Shape blk = makeBox(0, 0, 0, 25.4, 12.7, 12.7);
        TDF_Label root = st->NewShape();
        setLabelName(root, "InchBlocksAsm");
        TDF_Label l_blk = st->AddShape(blk, false);
        setLabelName(l_blk, "InchBlock");
        gp_Trsf t2;
        t2.SetTranslation(gp_Vec(38.1, 0, 0));
        setLabelName(st->AddComponent(root, l_blk, TopLoc_Location()), "Blk_1");
        setLabelName(st->AddComponent(root, l_blk, TopLoc_Location(t2)), "Blk_2");
        st->UpdateAssemblies();
        emitAssembly("W45", "45_asm_inch_two_blocks.step", "AP214IS", "IN",
                     "Two-instance XCAF assembly exported in INCH units",
                     doc, {blk, translateShape(blk, 38.1, 0, 0)});
    }

    // Category J (46-50): Industrial Real-World Composite Parts
    emitSingle("W46", "46_clevis_yoke.step", "industrial_composite", "AP214IS", "MM",
               "Clevis yoke with U-slot, rounded ears, cross-pin through-bore, and shank boss",
               build46ClevisYoke());
    emitSingle("W47", "47_pillow_block_bearing.step", "industrial_composite", "AP214IS", "MM",
               "Pillow-block bearing housing with mounting feet, bolt holes, and bearing journal bore",
               build47PillowBlockBearing());
    emitSingle("W48", "48_valve_body_three_port.step", "industrial_composite", "AP214IS", "MM",
               "Three-port flanged T-valve body with intersecting internal flow passages",
               build48ValveBodyThreePort());
    emitSingle("W49", "49_heat_sink_finned.step", "industrial_composite", "AP214IS", "MM",
               "Five-fin extruded heat sink with base plate and two mounting through-holes",
               build49HeatSinkFinned());
    emitSingle("W50", "50_gearbox_cover_plate.step", "industrial_composite", "AP214IS", "MM",
               "Filleted gearbox cover plate with central bearing boss, stiffener rib, and 4 bolt holes",
               build50GearboxCoverPlate());

    // Emit manifest metadata JSON (SHA-256 added by Python post-step).
    std::ofstream mf(out_dir / "manifest_raw.json", std::ios::binary | std::ios::trunc);
    mf << "[\n";
    for (size_t i = 0; i < records.size(); ++i) {
        const auto& r = records[i];
        mf << "  {"
           << "\"id\":" << jsonEscape(r.id) << ","
           << "\"file\":" << jsonEscape(r.file) << ","
           << "\"category\":" << jsonEscape(r.category) << ","
           << "\"schema\":" << jsonEscape(r.schema) << ","
           << "\"unit\":" << jsonEscape(r.unit) << ","
           << "\"is_assembly\":" << (r.is_assembly ? "true" : "false") << ","
           << "\"expected_solids\":" << r.expected_solids << ","
           << "\"expected_faces\":" << r.expected_faces << ","
           << "\"expected_volume_mm3\":" << std::setprecision(12) << r.expected_volume_mm3 << ","
           << "\"expected_area_mm2\":" << std::setprecision(12) << r.expected_area_mm2 << ","
           << "\"description\":" << jsonEscape(r.description)
           << "}" << (i + 1 < records.size() ? "," : "") << "\n";
    }
    mf << "]\n";
    std::cout << "Generated " << records.size() << " wild STEP fixtures into " << out_dir << "\n";
    return 0;
}

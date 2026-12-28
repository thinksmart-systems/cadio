// Standalone QA oracle for normal product transfer through the Open CASCADE STEP reader.
#include <BRepCheck_Analyzer.hxx>
#include <BRepClass3d_SolidClassifier.hxx>
#include <BRepGProp.hxx>
#include <GProp_GProps.hxx>
#include <STEPControl_Reader.hxx>
#include <TopExp_Explorer.hxx>

#include <algorithm>
#include <cmath>
#include <iomanip>
#include <iostream>
#include <string>
#include <vector>

constexpr double integrationPrecision = 1e-10;

// OCCT estimates the relative integration error. On multi-span spline walls the
// adaptive Gauss rule can stop above the requested precision. Re-integrate
// volume, centroid and inertia together, independently of the expected values.
bool volumeProperties(const TopoDS_Shape& shape, GProp_GProps& props) {
    const double error = BRepGProp::VolumeProperties(shape, props, integrationPrecision);
    if (!std::isfinite(error) || error < 0) return false;
    if (error <= integrationPrecision) return true;
    // Ask Gauss-Kronrod for a guard digit. The requested precision is an
    // integration target. The caller still checks the measured geometry.
    GProp_GProps refined;
    const double estimate = BRepGProp::VolumePropertiesGK(
        shape, refined, integrationPrecision * 0.1,
        /*OnlyClosed=*/false, /*IsUseSpan=*/false, /*CGFlag=*/true, /*IFlag=*/true);
    if (!std::isfinite(estimate) || estimate < 0 || estimate >= error) {
        std::cerr << "Volume integration did not converge: " << error << ", " << estimate << '\n';
        return false;
    }
    if (estimate > integrationPrecision)
        std::cerr << "Relative volume error estimate after refinement: " << estimate << '\n';
    props = refined;
    return true;
}

int main(int argc, char** argv) {
    // --measure-solids distinguishes a completed transfer that cannot
    // certify a solid from a reader that could not run or load the file.
    constexpr int rejectedShape = 3;
    const bool measure = argc == 3 && std::string(argv[2]) == "--measure-solids";
    const bool checkVoid = argc > 4 && std::string(argv[argc - 1]) == "--center-void";
    if (checkVoid) --argc;
    if (!measure && (argc < 4 || (argc - 4) % 3 != 0)) {
        std::cerr << "usage: check-step-transfer file.step expected_faces expected_volume_mm3 [center_x center_y center_z ...] [--center-void]\n       check-step-transfer file.step --measure-solids\n";
        return 2;
    }
    STEPControl_Reader reader;
    if (reader.ReadFile(argv[1]) != IFSelect_RetDone) {
        std::cerr << "Cannot read " << argv[1] << '\n';
        return 1;
    }
    const int roots = reader.NbRootsForTransfer();
    const int transferred = reader.TransferRoots();
    const TopoDS_Shape shape = reader.OneShape();
    if (roots != 1 || transferred != 1 || shape.IsNull()) {
        std::cerr << argv[1] << " offered " << roots << " roots and transferred " << transferred << '\n';
        return 1;
    }
    std::vector<gp_Pnt> centers;
    for (int i = 4; i < argc; i += 3)
        centers.emplace_back(std::stod(argv[i]), std::stod(argv[i + 1]), std::stod(argv[i + 2]));
    const int expected_solids = argc == 4 ? 1 : static_cast<int>(centers.size());
    int solids = 0, faces = 0;
    for (TopExp_Explorer it(shape, TopAbs_SOLID); it.More(); it.Next()) {
        ++solids;
        if (argc == 4) continue;
        GProp_GProps solid;
        if (!volumeProperties(it.Current(), solid)) return 1;
        const auto p = solid.CentreOfMass();
        if (measure) {
            const auto& body = it.Current();
            if (!BRepCheck_Analyzer(body).IsValid()) {
                std::cerr << "Invalid solid " << solids << '\n';
                return rejectedShape;
            }
            GProp_GProps surface;
            BRepGProp::SurfaceProperties(body, surface, integrationPrecision);
            const auto frame = body.Location().Transformation();
            std::cout << std::setprecision(17) << "SOLID";
            for (int row = 1; row <= 3; ++row)
                for (int col = 1; col <= 4; ++col)
                    std::cout << ' ' << frame.Value(row, col);
            std::cout << ' ' << solid.Mass() << ' ' << surface.Mass()
                      << ' ' << p.X() << ' ' << p.Y() << ' ' << p.Z();
            // Express the centroidal tensor in the part's frame, as in the BOM source.
            const auto rotation = frame.VectorialPart();
            const auto inertia = rotation.Transposed() * solid.MatrixOfInertia() * rotation;
            for (int row = 1; row <= 3; ++row)
                for (int col = 1; col <= 3; ++col)
                    std::cout << ' ' << inertia.Value(row, col);
            std::cout << '\n';
            continue;
        }
        const auto match = std::find_if(centers.begin(), centers.end(),
            [&](const gp_Pnt& expected) { return expected.Distance(p) < 1e-6; });
        if (match == centers.end()) {
            std::cerr << "Unexpected solid center: " << p.X() << ' ' << p.Y() << ' ' << p.Z() << '\n';
            return 1;
        }
        if (checkVoid) {
            int shells = 0;
            for (TopExp_Explorer s(it.Current(), TopAbs_SHELL); s.More(); s.Next()) ++shells;
            BRepClass3d_SolidClassifier test(it.Current(), *match, 1e-7);
            if (shells != 2 || test.State() != TopAbs_OUT) {
                std::cerr << "Expected two shells with an empty center\n";
                return 1;
            }
        }
        centers.erase(match);
    }
    if (measure) {
        if (solids > 0 && BRepCheck_Analyzer(shape).IsValid()) return 0;
        std::cerr << (solids == 0 ? "No solids" : "Invalid transferred shape") << '\n';
        return rejectedShape;
    }
    for (TopExp_Explorer it(shape, TopAbs_FACE); it.More(); it.Next()) ++faces;
    const bool valid = BRepCheck_Analyzer(shape).IsValid();
    GProp_GProps mass;
    if (!volumeProperties(shape, mass)) return 1;
    const double volume = mass.Mass();
    std::cout << std::setprecision(15) << argv[1] << " roots=" << roots << " transferred=" << transferred
              << " solids=" << solids << " faces=" << faces << " valid=" << valid
              << " volume_mm3=" << volume << '\n';
    return (valid && centers.empty() && solids == expected_solids && faces == std::stoi(argv[2])
            && std::abs(volume - std::stod(argv[3])) <= 1e-5) ? 0 : 1;
}

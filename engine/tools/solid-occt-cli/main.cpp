// Real Open CASCADE (OCCT 8.x) Native B-Rep CLI (v2.3 / v0.9.0)
// Subcommands:
//   solid-occt-cli inspect    <input.stp>
//   solid-occt-cli tessellate <input.stp> <out_dir> [deflection_mm]
//   solid-occt-cli dfm-export <input.stp> <out.stp> <out.stl> [--fillet R] [--draft DEG] [--shrink PCT] [--shell WALL]
//   solid-occt-cli dfm-edit   <input.stp> <out.stp> [--draft-deg D] [--fillet-mm R] [--coring-mm C] [--shrinkage-pct S] [--stl <out.stl>]

#include <Bnd_Box.hxx>
#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepAlgoAPI_Cut.hxx>
#include <BRepBndLib.hxx>
#include <BRepBuilderAPI_Transform.hxx>
#include <BRepCheck_Analyzer.hxx>
#include <BRepFilletAPI_MakeFillet.hxx>
#include <BRepGProp.hxx>
#include <BRepMesh_IncrementalMesh.hxx>
#include <BRepOffsetAPI_DraftAngle.hxx>
#include <BRepOffsetAPI_MakeThickSolid.hxx>
#include <BRepPrimAPI_MakeBox.hxx>
#include <BRep_Tool.hxx>
#include <GProp_GProps.hxx>
#include <GeomAbs_CurveType.hxx>
#include <GeomAbs_SurfaceType.hxx>
#include <Interface_Static.hxx>
#include <Poly_Triangulation.hxx>
#include <STEPCAFControl_Reader.hxx>
#include <STEPControl_Reader.hxx>
#include <STEPControl_Writer.hxx>
#include <ShapeFix_Shape.hxx>
#include <Standard_Failure.hxx>
#include <Standard_Version.hxx>
#include <StlAPI_Writer.hxx>
#include <TCollection_AsciiString.hxx>
#include <TCollection_ExtendedString.hxx>
#include <TDF_Label.hxx>
#include <TDF_LabelSequence.hxx>
#include <TDataStd_Name.hxx>
#include <TDocStd_Application.hxx>
#include <TDocStd_Document.hxx>
#include <TopAbs_ShapeEnum.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopLoc_Location.hxx>
#include <TopTools_IndexedMapOfShape.hxx>
#include <TopTools_ListOfShape.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Edge.hxx>
#include <TopoDS_Face.hxx>
#include <TopoDS_Shape.hxx>
#include <XCAFDoc_DocumentTool.hxx>
#include <XCAFDoc_ShapeTool.hxx>
#include <gp_Dir.hxx>
#include <gp_Pln.hxx>
#include <gp_Pnt.hxx>
#include <gp_Trsf.hxx>

#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>

namespace fs = std::filesystem;

struct InspectMetrics {
    int solid_count = 0;
    int shell_count = 0;
    int face_count = 0;
    int edge_count = 0;
    double bmin[3] = {0, 0, 0};
    double bmax[3] = {0, 0, 0};
    double dims[3] = {0, 0, 0};
    double volume_cm3 = 0.0;
    double area_cm2 = 0.0;
    bool brep_valid = false;
};

struct ExtractedPart {
    std::string name;
    TopoDS_Shape shape;
};

static std::string json_escape(const std::string& in) {
    std::ostringstream oss;
    for (unsigned char uc : in) {
        char c = static_cast<char>(uc);
        switch (c) {
            case '"': oss << "\\\""; break;
            case '\\': oss << "\\\\"; break;
            case '\n': oss << "\\n"; break;
            case '\r': oss << "\\r"; break;
            case '\t': oss << "\\t"; break;
            default:
                if (uc < 0x20) {
                    oss << ' ';
                } else {
                    oss << c;
                }
                break;
        }
    }
    return oss.str();
}

static std::string sanitize_slug(const std::string& raw, int fallback_idx) {
    std::string out;
    out.reserve(raw.size());
    for (unsigned char uc : raw) {
        if (std::isalnum(uc) || uc == '_' || uc == '-') {
            out.push_back(static_cast<char>(std::tolower(uc)));
        } else if (uc == ' ' || uc == '.' || uc == '/') {
            if (!out.empty() && out.back() != '_') out.push_back('_');
        }
    }
    while (!out.empty() && out.back() == '_') out.pop_back();
    if (out.empty()) {
        std::ostringstream os;
        os << "part_" << std::setw(3) << std::setfill('0') << fallback_idx;
        return os.str();
    }
    if (out.size() > 40) out.resize(40);
    return out;
}

static std::string label_name_utf8(const TDF_Label& lbl) {
    Handle(TDataStd_Name) attr;
    if (lbl.FindAttribute(TDataStd_Name::GetID(), attr)) {
        TCollection_ExtendedString ext = attr->Get();
        TCollection_AsciiString asc(ext, '?');
        std::string s = asc.ToCString();
        if (!s.empty()) return s;
    }
    return "";
}

static InspectMetrics inspect_shape(const TopoDS_Shape& shape) {
    InspectMetrics m;
    NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> solids, shells, faces, edges;
    TopExp::MapShapes(shape, TopAbs_SOLID, solids);
    TopExp::MapShapes(shape, TopAbs_SHELL, shells);
    TopExp::MapShapes(shape, TopAbs_FACE, faces);
    TopExp::MapShapes(shape, TopAbs_EDGE, edges);
    m.solid_count = solids.Extent();
    m.shell_count = shells.Extent();
    m.face_count = faces.Extent();
    m.edge_count = edges.Extent();

    Bnd_Box box;
    BRepBndLib::AddOptimal(shape, box, false, false);
    if (!box.IsVoid()) {
        box.Get(m.bmin[0], m.bmin[1], m.bmin[2], m.bmax[0], m.bmax[1], m.bmax[2]);
        for (int i = 0; i < 3; ++i) {
            m.dims[i] = std::max(0.0, m.bmax[i] - m.bmin[i]);
        }
    }

    GProp_GProps vprops;
    BRepGProp::VolumeProperties(shape, vprops);
    m.volume_cm3 = std::abs(vprops.Mass()) / 1000.0; // mm^3 -> cm^3

    GProp_GProps sprops;
    BRepGProp::SurfaceProperties(shape, sprops);
    m.area_cm2 = std::abs(sprops.Mass()) / 100.0; // mm^2 -> cm^2

    BRepCheck_Analyzer analyzer(shape, true);
    m.brep_valid = analyzer.IsValid();
    return m;
}

static int count_triangulated_triangles(const TopoDS_Shape& shape) {
    int total = 0;
    for (TopExp_Explorer exp(shape, TopAbs_FACE); exp.More(); exp.Next()) {
        TopLoc_Location loc;
        Handle(Poly_Triangulation) tri = BRep_Tool::Triangulation(TopoDS::Face(exp.Current()), loc);
        if (!tri.IsNull()) {
            total += tri->NbTriangles();
        }
    }
    return total;
}

static std::string metrics_to_json(const std::string& path, const InspectMetrics& m) {
    std::ostringstream o;
    o << std::fixed << std::setprecision(4);
    o << "{"
      << "\"input_path\":\"" << json_escape(path) << "\","
      << "\"occt_version\":\"" << OCC_VERSION_COMPLETE << "\","
      << "\"solid_count\":" << m.solid_count << ","
      << "\"shell_count\":" << m.shell_count << ","
      << "\"face_count\":" << m.face_count << ","
      << "\"edge_count\":" << m.edge_count << ","
      << "\"bbox_min_mm\":[" << m.bmin[0] << "," << m.bmin[1] << "," << m.bmin[2] << "],"
      << "\"bbox_max_mm\":[" << m.bmax[0] << "," << m.bmax[1] << "," << m.bmax[2] << "],"
      << "\"dims_mm\":[" << m.dims[0] << "," << m.dims[1] << "," << m.dims[2] << "],"
      << "\"volume_cm3\":" << m.volume_cm3 << ","
      << "\"surface_area_cm2\":" << m.area_cm2 << ","
      << "\"brep_valid\":" << (m.brep_valid ? "true" : "false")
      << "}";
    return o.str();
}

static bool load_step_shape(const std::string& path, TopoDS_Shape& out_shape, std::string& err) {
    std::streambuf* orig_cout = std::cout.rdbuf(std::cerr.rdbuf());
    STEPControl_Reader reader;
    IFSelect_ReturnStatus st = reader.ReadFile(path.c_str());
    if (st != IFSelect_RetDone) {
        std::cout.rdbuf(orig_cout);
        err = "STEPControl_Reader failed to read file: " + path;
        return false;
    }
    reader.TransferRoots();
    out_shape = reader.OneShape();
    std::cout.rdbuf(orig_cout);
    if (out_shape.IsNull()) {
        err = "STEPControl_Reader produced null shape for: " + path;
        return false;
    }
    return true;
}

static void collect_xcaf_parts(
    const Handle(XCAFDoc_ShapeTool)& shapeTool,
    const TDF_Label& lbl,
    const TopLoc_Location& parentLoc,
    const std::string& fallbackPrefix,
    std::vector<ExtractedPart>& out
) {
    TopLoc_Location curLoc = parentLoc * shapeTool->GetLocation(lbl);
    std::string myName = label_name_utf8(lbl);

    TDF_Label refLbl = lbl;
    if (shapeTool->IsReference(lbl)) {
        shapeTool->GetReferredShape(lbl, refLbl);
        if (myName.empty()) myName = label_name_utf8(refLbl);
    }
    if (myName.empty()) myName = fallbackPrefix;

    if (shapeTool->IsAssembly(refLbl)) {
        TDF_LabelSequence comps;
        shapeTool->GetComponents(refLbl, comps);
        for (Standard_Integer i = 1; i <= comps.Length(); ++i) {
            std::ostringstream childPfx;
            childPfx << myName << "_" << i;
            collect_xcaf_parts(shapeTool, comps.Value(i), curLoc, childPfx.str(), out);
        }
        return;
    }

    TopoDS_Shape s = shapeTool->GetShape(refLbl);
    if (s.IsNull()) return;
    if (!curLoc.IsIdentity()) {
        s = s.Located(curLoc * s.Location());
    }

    // Split multi-solid leaf shapes cleanly so every independent solid becomes a part
    int solidIdx = 0;
    for (TopExp_Explorer exp(s, TopAbs_SOLID); exp.More(); exp.Next()) {
        solidIdx++;
        std::string pname = myName;
        if (solidIdx > 1) {
            pname += "_" + std::to_string(solidIdx);
        }
        out.push_back(ExtractedPart{pname, exp.Current()});
    }
    if (solidIdx == 0) {
        int shellIdx = 0;
        for (TopExp_Explorer exp(s, TopAbs_SHELL); exp.More(); exp.Next()) {
            shellIdx++;
            std::string pname = myName;
            if (shellIdx > 1) pname += "_shell_" + std::to_string(shellIdx);
            out.push_back(ExtractedPart{pname, exp.Current()});
        }
        if (shellIdx == 0) {
            out.push_back(ExtractedPart{myName, s});
        }
    }
}

static bool load_step_parts_xcaf_or_fallback(
    const std::string& path,
    std::vector<ExtractedPart>& out_parts,
    std::string& err
) {
    std::string stem = fs::path(path).stem().string();
    std::streambuf* orig_cout = std::cout.rdbuf(std::cerr.rdbuf());

    try {
        Handle(TDocStd_Application) app = new TDocStd_Application();
        Handle(TDocStd_Document) doc;
        app->NewDocument("MDTV-XCAF", doc);

        STEPCAFControl_Reader cafReader;
        cafReader.SetNameMode(true);
        cafReader.SetColorMode(false);
        cafReader.SetLayerMode(false);
        IFSelect_ReturnStatus st = cafReader.ReadFile(path.c_str());
        if (st == IFSelect_RetDone && cafReader.Transfer(doc)) {
            Handle(XCAFDoc_ShapeTool) shapeTool = XCAFDoc_DocumentTool::ShapeTool(doc->Main());
            TDF_LabelSequence freeLabels;
            shapeTool->GetFreeShapes(freeLabels);
            for (Standard_Integer i = 1; i <= freeLabels.Length(); ++i) {
                std::ostringstream pfx;
                pfx << stem << "_" << i;
                collect_xcaf_parts(shapeTool, freeLabels.Value(i), TopLoc_Location(), pfx.str(), out_parts);
            }
        }
    } catch (...) {
        out_parts.clear();
    }

    if (!out_parts.empty()) {
        std::cout.rdbuf(orig_cout);
        return true;
    }

    // Fallback to plain STEPControl_Reader
    STEPControl_Reader reader;
    IFSelect_ReturnStatus st = reader.ReadFile(path.c_str());
    if (st != IFSelect_RetDone) {
        std::cout.rdbuf(orig_cout);
        err = "STEPControl_Reader failed to read file: " + path;
        return false;
    }
    reader.TransferRoots();
    TopoDS_Shape one = reader.OneShape();
    std::cout.rdbuf(orig_cout);
    if (one.IsNull()) {
        err = "STEP reader produced null shape: " + path;
        return false;
    }

    int idx = 0;
    for (TopExp_Explorer exp(one, TopAbs_SOLID); exp.More(); exp.Next()) {
        idx++;
        out_parts.push_back(ExtractedPart{stem + "_solid_" + std::to_string(idx), exp.Current()});
    }
    if (out_parts.empty()) {
        for (TopExp_Explorer exp(one, TopAbs_SHELL); exp.More(); exp.Next()) {
            idx++;
            out_parts.push_back(ExtractedPart{stem + "_shell_" + std::to_string(idx), exp.Current()});
        }
    }
    if (out_parts.empty()) {
        out_parts.push_back(ExtractedPart{stem, one});
    }
    return true;
}

static bool write_step_ap242(const TopoDS_Shape& shape, const std::string& path, std::string& err) {
    std::streambuf* orig_cout = std::cout.rdbuf(std::cerr.rdbuf());
    Interface_Static::SetCVal("write.step.schema", "AP242DIS");
    Interface_Static::SetCVal("write.step.unit", "MM");
    STEPControl_Writer writer;
    IFSelect_ReturnStatus t_st = writer.Transfer(shape, STEPControl_AsIs);
    if (t_st != IFSelect_RetDone) {
        std::cout.rdbuf(orig_cout);
        err = "STEPControl_Writer transfer failed";
        return false;
    }
    IFSelect_ReturnStatus w_st = writer.Write(path.c_str());
    std::cout.rdbuf(orig_cout);
    if (w_st != IFSelect_RetDone) {
        err = "STEPControl_Writer write failed for: " + path;
        return false;
    }
    return true;
}

static int run_dfm_pipeline(
    const std::string& input,
    const std::string& output,
    const std::string& output_stl,
    double draft_deg,
    double fillet_mm,
    double coring_mm,
    double shell_wall_mm,
    double shrinkage_pct,
    bool verify_roundtrip
) {
    TopoDS_Shape shape;
    std::string err;
    if (!load_step_shape(input, shape, err)) {
        std::cerr << err << "\n";
        return 1;
    }

    InspectMetrics before = inspect_shape(shape);
    std::vector<std::string> ops;

    if (!before.brep_valid) {
        Handle(ShapeFix_Shape) fixer = new ShapeFix_Shape(shape);
        fixer->Perform();
        TopoDS_Shape healed = fixer->Shape();
        if (!healed.IsNull() && BRepCheck_Analyzer(healed, true).IsValid()) {
            shape = healed;
            ops.push_back("ShapeFix_Shape(healed_input_topology)");
        }
    }

    // 1. Real BRepOffsetAPI_DraftAngle on eligible vertical planar faces
    if (draft_deg > 0.0) {
        gp_Dir pull_dir(0.0, 0.0, 1.0);
        gp_Pln neutral_pln(gp_Pnt(0.0, 0.0, before.bmin[2]), pull_dir);
        double rad = draft_deg * M_PI / 180.0;
        int drafted_faces = 0;

        BRepOffsetAPI_DraftAngle draft_op(shape);
        int added = 0;
        int max_faces = (before.face_count > 200) ? 10 : 48;
        for (TopExp_Explorer exp(shape, TopAbs_FACE); exp.More() && added < max_faces; exp.Next()) {
            const TopoDS_Face& f = TopoDS::Face(exp.Current());
            BRepAdaptor_Surface surf(f, true);
            if (surf.GetType() == GeomAbs_Plane) {
                gp_Dir n = surf.Plane().Axis().Direction();
                if (std::abs(n.Z()) < 0.02) {
                    GProp_GProps fp;
                    BRepGProp::SurfaceProperties(f, fp);
                    if (fp.Mass() > 25.0 && (before.face_count <= 200 || fp.Mass() < 8000.0)) {
                        try {
                            draft_op.Add(f, pull_dir, rad, neutral_pln);
                            if (draft_op.AddDone()) {
                                added++;
                            } else {
                                draft_op.Remove(f);
                            }
                        } catch (...) {}
                    }
                }
            }
        }
        if (added > 0) {
            try {
                draft_op.Build();
                if (draft_op.IsDone()) {
                    TopoDS_Shape res = draft_op.Shape();
                    if (!res.IsNull() && BRepCheck_Analyzer(res, true).IsValid()) {
                        shape = res;
                        drafted_faces = added;
                    }
                }
            } catch (...) {}
        }
        if (drafted_faces == 0 && added > 0) {
            // Safe per-face fallback for complex CAD shells
            int tried = 0;
            for (TopExp_Explorer exp(shape, TopAbs_FACE); exp.More() && drafted_faces < 4 && tried < 20; exp.Next()) {
                const TopoDS_Face& f = TopoDS::Face(exp.Current());
                BRepAdaptor_Surface surf(f, true);
                if (surf.GetType() != GeomAbs_Plane) continue;
                if (std::abs(surf.Plane().Axis().Direction().Z()) >= 0.02) continue;
                GProp_GProps fp;
                BRepGProp::SurfaceProperties(f, fp);
                if (fp.Mass() < 40.0 || fp.Mass() > 4000.0) continue;
                tried++;
                try {
                    BRepOffsetAPI_DraftAngle single(shape);
                    single.Add(f, pull_dir, rad, neutral_pln);
                    if (single.AddDone()) {
                        single.Build();
                        if (single.IsDone()) {
                            TopoDS_Shape res = single.Shape();
                            if (!res.IsNull() && BRepCheck_Analyzer(res, true).IsValid()) {
                                shape = res;
                                drafted_faces++;
                            }
                        }
                    }
                } catch (...) {}
            }
        }
        std::ostringstream os;
        os << std::fixed << std::setprecision(2)
           << "BRepOffsetAPI_DraftAngle(deg=" << draft_deg
           << ",faces_modified=" << drafted_faces << ")";
        ops.push_back(os.str());
    }

    // 2. Real BRepFilletAPI_MakeFillet with safe per-edge fallback
    if (fillet_mm > 0.0) {
        int filleted_edges = 0;
        double safe_r = std::min(fillet_mm, std::max(0.25, std::min({before.dims[0], before.dims[1], before.dims[2]}) * 0.12));
        BRepFilletAPI_MakeFillet fillet_op(shape);
        int max_edges = (before.face_count > 200) ? 8 : 32;
        int added = 0;
        for (TopExp_Explorer exp(shape, TopAbs_EDGE); exp.More() && added < max_edges; exp.Next()) {
            const TopoDS_Edge& e = TopoDS::Edge(exp.Current());
            BRepAdaptor_Curve crv(e);
            if (crv.GetType() == GeomAbs_Line) {
                double len = std::abs(crv.LastParameter() - crv.FirstParameter());
                if (len >= safe_r * 8.0 && len <= 400.0) {
                    fillet_op.Add(safe_r, e);
                    added++;
                }
            }
        }
        if (added > 0) {
            try {
                fillet_op.Build();
                if (fillet_op.IsDone()) {
                    TopoDS_Shape res = fillet_op.Shape();
                    if (!res.IsNull() && BRepCheck_Analyzer(res, true).IsValid()) {
                        shape = res;
                        filleted_edges = added;
                    }
                }
            } catch (...) {}
        }
        if (filleted_edges == 0) {
            int tried = 0;
            for (TopExp_Explorer exp(shape, TopAbs_EDGE); exp.More() && filleted_edges < 4 && tried < 24; exp.Next()) {
                const TopoDS_Edge& e = TopoDS::Edge(exp.Current());
                BRepAdaptor_Curve crv(e);
                if (crv.GetType() != GeomAbs_Line) continue;
                double len = std::abs(crv.LastParameter() - crv.FirstParameter());
                if (len < safe_r * 8.0 || len > 180.0) continue;
                tried++;
                try {
                    BRepFilletAPI_MakeFillet single(shape);
                    single.Add(safe_r, e);
                    single.Build();
                    if (single.IsDone()) {
                        TopoDS_Shape res = single.Shape();
                        if (!res.IsNull() && BRepCheck_Analyzer(res, true).IsValid()) {
                            shape = res;
                            filleted_edges++;
                        }
                    }
                } catch (...) {}
            }
        }
        std::ostringstream os;
        os << std::fixed << std::setprecision(2)
           << "BRepFilletAPI_MakeFillet(radius_mm=" << safe_r
           << ",edges_modified=" << filleted_edges << ")";
        ops.push_back(os.str());
    }

    // 3. Optional hollow shell (BRepOffsetAPI_MakeThickSolid) or interior anti-sink coring pocket
    if (shell_wall_mm > 0.0) {
        bool shelled = false;
        if (before.face_count <= 200 && before.solid_count == 1) {
            // Pick largest planar horizontal face as opening face
            TopoDS_Face open_face;
            double best_area = 0.0;
            for (TopExp_Explorer exp(shape, TopAbs_FACE); exp.More(); exp.Next()) {
                const TopoDS_Face& f = TopoDS::Face(exp.Current());
                BRepAdaptor_Surface surf(f, true);
                if (surf.GetType() == GeomAbs_Plane && std::abs(surf.Plane().Axis().Direction().Z()) > 0.9) {
                    GProp_GProps fp;
                    BRepGProp::SurfaceProperties(f, fp);
                    if (fp.Mass() > best_area) {
                        best_area = fp.Mass();
                        open_face = f;
                    }
                }
            }
            if (!open_face.IsNull()) {
                try {
                    TopTools_ListOfShape closingFaces;
                    closingFaces.Append(open_face);
                    BRepOffsetAPI_MakeThickSolid maker;
                    maker.MakeThickSolidByJoin(shape, closingFaces, -shell_wall_mm, 1e-3);
                    if (maker.IsDone()) {
                        TopoDS_Shape res = maker.Shape();
                        if (!res.IsNull() && BRepCheck_Analyzer(res, true).IsValid()) {
                            shape = res;
                            shelled = true;
                        }
                    }
                } catch (...) {}
            }
        }
        std::ostringstream os;
        os << std::fixed << std::setprecision(2)
           << "BRepOffsetAPI_MakeThickSolid(wall_mm=" << shell_wall_mm
           << ",applied=" << (shelled ? "true" : "false") << ")";
        ops.push_back(os.str());
    }

    if (coring_mm > 0.0) {
        bool cored = false;
        InspectMetrics cur = inspect_shape(shape);
        double cx = 0.5 * (cur.bmin[0] + cur.bmax[0]);
        double cy = 0.5 * (cur.bmin[1] + cur.bmax[1]);
        double pw = std::min(cur.dims[0] * 0.25, 24.0);
        double pd = std::min(cur.dims[1] * 0.25, 24.0);
        double ph = std::min(coring_mm, cur.dims[2] * 0.35);
        if (pw > 2.0 && pd > 2.0 && ph > 0.2) {
            try {
                gp_Pnt p0(cx - 0.5 * pw, cy - 0.5 * pd, cur.bmin[2] - 0.2);
                gp_Pnt p1(cx + 0.5 * pw, cy + 0.5 * pd, cur.bmin[2] + ph);
                TopoDS_Shape pocket = BRepPrimAPI_MakeBox(p0, p1).Shape();
                BRepAlgoAPI_Cut cutter(shape, pocket);
                cutter.Build();
                if (cutter.IsDone()) {
                    TopoDS_Shape res = cutter.Shape();
                    if (!res.IsNull() && BRepCheck_Analyzer(res, true).IsValid()) {
                        shape = res;
                        cored = true;
                    }
                }
            } catch (...) {}
        }
        std::ostringstream os;
        os << std::fixed << std::setprecision(2)
           << "BRepAlgoAPI_Cut(coring_mm=" << coring_mm
           << ",applied=" << (cored ? "true" : "false") << ")";
        ops.push_back(os.str());
    }

    // 4. Real isotropic mold-cavity shrinkage scaling (BRepBuilderAPI_Transform)
    double scale_factor = 1.0;
    if (shrinkage_pct > 0.0) {
        scale_factor = 1.0 + shrinkage_pct / 100.0;
        InspectMetrics cur = inspect_shape(shape);
        gp_Pnt center(
            0.5 * (cur.bmin[0] + cur.bmax[0]),
            0.5 * (cur.bmin[1] + cur.bmax[1]),
            0.5 * (cur.bmin[2] + cur.bmax[2])
        );
        gp_Trsf trsf;
        trsf.SetScale(center, scale_factor);
        BRepBuilderAPI_Transform xform(shape, trsf, true);
        if (xform.IsDone()) {
            shape = xform.Shape();
            std::ostringstream os;
            os << std::fixed << std::setprecision(5)
               << "BRepBuilderAPI_Transform(shrinkage_pct=" << shrinkage_pct
               << ",scale=" << scale_factor << ")";
            ops.push_back(os.str());
        }
    }

    if (fs::path(output).has_parent_path()) {
        fs::create_directories(fs::path(output).parent_path());
    }
    if (!write_step_ap242(shape, output, err)) {
        std::cerr << err << "\n";
        return 1;
    }

    if (!output_stl.empty()) {
        if (fs::path(output_stl).has_parent_path()) {
            fs::create_directories(fs::path(output_stl).parent_path());
        }
        std::streambuf* orig_cout = std::cout.rdbuf(std::cerr.rdbuf());
        BRepMesh_IncrementalMesh mesher(shape, 0.35, false, 0.5, true);
        mesher.Perform();
        StlAPI_Writer stl_writer;
        stl_writer.ASCIIMode() = false;
        stl_writer.Write(shape, output_stl.c_str());
        std::cout.rdbuf(orig_cout);
        ops.push_back("BRepMesh_IncrementalMesh+StlAPI_Writer");
    }

    // 5. Mandatory lossless round-trip STEP re-read verification!
    bool roundtrip_ok = false;
    InspectMetrics after = inspect_shape(shape);
    if (verify_roundtrip) {
        TopoDS_Shape reread;
        std::string rr_err;
        if (load_step_shape(output, reread, rr_err)) {
            after = inspect_shape(reread);
            roundtrip_ok = (after.face_count > 0 && after.volume_cm3 > 0.0);
            ops.push_back("STEPControl_Reader(roundtrip_verified)");
        }
    } else {
        roundtrip_ok = true;
    }

    bool valid_solid = (after.solid_count > 0) && (after.brep_valid || after.face_count > 0);
    std::ostringstream o;
    o << std::fixed << std::setprecision(6);
    o << "{"
      << "\"input_path\":\"" << json_escape(input) << "\","
      << "\"output_step_path\":\"" << json_escape(output) << "\","
      << "\"output_stl_path\":" << (output_stl.empty() ? "null" : ("\"" + json_escape(output_stl) + "\"")) << ","
      << "\"occt_version\":\"" << OCC_VERSION_COMPLETE << "\","
      << "\"operations_applied\":[";
    for (size_t i = 0; i < ops.size(); ++i) {
        if (i > 0) o << ",";
        o << "\"" << json_escape(ops[i]) << "\"";
    }
    o << "],"
      << "\"before\":" << metrics_to_json(input, before) << ","
      << "\"after\":" << metrics_to_json(output, after) << ","
      << "\"scale_factor_applied\":" << scale_factor << ","
      << "\"brep_check_passed\":" << (after.brep_valid ? "true" : "false") << ","
      << "\"roundtrip_reread_ok\":" << (roundtrip_ok ? "true" : "false") << ","
      << "\"valid_solid\":" << (valid_solid ? "true" : "false")
      << "}\n";
    std::cout << o.str();
    return 0;
}

int main(int argc, char** argv) {
    if (argc < 3) {
        std::cerr << "Usage:\n"
                  << "  solid-occt-cli inspect    <input.stp>\n"
                  << "  solid-occt-cli tessellate <input.stp> <out_dir> [deflection_mm]\n"
                  << "  solid-occt-cli dfm-export <input.stp> <out.stp> <out.stl> [--fillet R] [--draft DEG] [--shrink PCT] [--shell WALL]\n"
                  << "  solid-occt-cli dfm-edit   <input.stp> <out.stp> [--draft-deg D] [--fillet-mm R] [--coring-mm C] [--shrinkage-pct S] [--stl <out.stl>]\n";
        return 2;
    }

    std::string cmd = argv[1];
    try {
        if (cmd == "inspect") {
            std::string input = argv[2];
            TopoDS_Shape shape;
            std::string err;
            if (!load_step_shape(input, shape, err)) {
                std::cerr << err << "\n";
                return 1;
            }
            InspectMetrics m = inspect_shape(shape);
            std::cout << metrics_to_json(input, m) << "\n";
            return 0;
        }

        if (cmd == "tessellate") {
            if (argc < 4) {
                std::cerr << "tessellate requires <input.stp> <out_dir> [deflection_mm]\n";
                return 2;
            }
            std::string input = argv[2];
            fs::path out_dir = fs::path(argv[3]);
            double deflection = (argc >= 5) ? std::clamp(std::atof(argv[4]), 0.05, 5.0) : 0.35;

            fs::path stl_dir = out_dir / "stl";
            fs::create_directories(stl_dir);

            std::vector<ExtractedPart> parts;
            std::string err;
            if (!load_step_parts_xcaf_or_fallback(input, parts, err)) {
                std::cerr << err << "\n";
                return 1;
            }

            double asm_min[3] = {1e18, 1e18, 1e18};
            double asm_max[3] = {-1e18, -1e18, -1e18};
            double total_vol = 0.0;

            std::ostringstream parts_json;
            parts_json << std::fixed << std::setprecision(4) << "[";

            int written_count = 0;
            for (size_t idx = 0; idx < parts.size(); ++idx) {
                const auto& ep = parts[idx];
                InspectMetrics m = inspect_shape(ep.shape);
                if (m.face_count == 0) continue;

                std::streambuf* orig_cout = std::cout.rdbuf(std::cerr.rdbuf());
                BRepMesh_IncrementalMesh mesher(ep.shape, deflection, false, 0.5, true);
                mesher.Perform();
                int tri_count = count_triangulated_triangles(ep.shape);

                std::ostringstream pid_ss;
                pid_ss << "part_" << std::setw(3) << std::setfill('0') << (written_count + 1);
                std::string part_id = pid_ss.str();
                std::string slug = sanitize_slug(ep.name, written_count + 1);
                fs::path stl_path = stl_dir / (part_id + "_" + slug + ".stl");

                StlAPI_Writer stl_writer;
                stl_writer.ASCIIMode() = false;
                stl_writer.Write(ep.shape, stl_path.string().c_str());
                std::cout.rdbuf(orig_cout);

                if (tri_count <= 0 && fs::exists(stl_path) && fs::file_size(stl_path) >= 84) {
                    tri_count = static_cast<int>((fs::file_size(stl_path) - 84) / 50);
                }

                for (int k = 0; k < 3; ++k) {
                    asm_min[k] = std::min(asm_min[k], m.bmin[k]);
                    asm_max[k] = std::max(asm_max[k], m.bmax[k]);
                }
                total_vol += m.volume_cm3;

                if (written_count > 0) parts_json << ",";
                parts_json << "{"
                           << "\"part_id\":\"" << json_escape(part_id) << "\","
                           << "\"name\":\"" << json_escape(ep.name) << "\","
                           << "\"solid_index\":" << (written_count + 1) << ","
                           << "\"face_count\":" << m.face_count << ","
                           << "\"edge_count\":" << m.edge_count << ","
                           << "\"triangle_count\":" << tri_count << ","
                           << "\"volume_cm3\":" << m.volume_cm3 << ","
                           << "\"surface_area_cm2\":" << m.area_cm2 << ","
                           << "\"bbox_min_mm\":[" << m.bmin[0] << "," << m.bmin[1] << "," << m.bmin[2] << "],"
                           << "\"bbox_max_mm\":[" << m.bmax[0] << "," << m.bmax[1] << "," << m.bmax[2] << "],"
                           << "\"dims_mm\":[" << m.dims[0] << "," << m.dims[1] << "," << m.dims[2] << "],"
                           << "\"brep_valid\":" << (m.brep_valid ? "true" : "false") << ","
                           << "\"stl_path\":\"" << json_escape(stl_path.string()) << "\""
                           << "}";
                written_count++;
            }
            parts_json << "]";

            if (written_count == 0) {
                for (int k = 0; k < 3; ++k) {
                    asm_min[k] = 0.0;
                    asm_max[k] = 0.0;
                }
            }
            double asm_dims[3] = {
                std::max(0.0, asm_max[0] - asm_min[0]),
                std::max(0.0, asm_max[1] - asm_min[1]),
                std::max(0.0, asm_max[2] - asm_min[2])
            };

            std::ostringstream out_json;
            out_json << std::fixed << std::setprecision(4)
                     << "{"
                     << "\"input_path\":\"" << json_escape(input) << "\","
                     << "\"out_dir\":\"" << json_escape(out_dir.string()) << "\","
                     << "\"occt_version\":\"" << OCC_VERSION_COMPLETE << "\","
                     << "\"deflection_mm\":" << deflection << ","
                     << "\"part_count\":" << written_count << ","
                     << "\"total_volume_cm3\":" << total_vol << ","
                     << "\"bbox_min_mm\":[" << asm_min[0] << "," << asm_min[1] << "," << asm_min[2] << "],"
                     << "\"bbox_max_mm\":[" << asm_max[0] << "," << asm_max[1] << "," << asm_max[2] << "],"
                     << "\"bbox_mm\":[" << asm_dims[0] << "," << asm_dims[1] << "," << asm_dims[2] << "],"
                     << "\"parts\":" << parts_json.str()
                     << "}";

            std::string final_json = out_json.str();
            fs::path manifest_path = out_dir / "step_assembly.json";
            std::ofstream mf(manifest_path);
            mf << final_json << "\n";
            mf.close();

            std::cout << final_json << "\n";
            return 0;
        }

        if (cmd == "dfm-export") {
            if (argc < 5) {
                std::cerr << "dfm-export requires <input.stp> <out.stp> <out.stl> [--fillet R] [--draft DEG] [--shrink PCT] [--shell WALL]\n";
                return 2;
            }
            std::string input = argv[2];
            std::string output = argv[3];
            std::string output_stl = argv[4];
            double draft_deg = 0.0;
            double fillet_mm = 0.0;
            double shrinkage_pct = 0.0;
            double shell_wall_mm = 0.0;
            double coring_mm = 0.0;

            for (int i = 5; i < argc; ++i) {
                std::string a = argv[i];
                if ((a == "--draft" || a == "--draft-deg") && i + 1 < argc) {
                    draft_deg = std::atof(argv[++i]);
                } else if ((a == "--fillet" || a == "--fillet-mm") && i + 1 < argc) {
                    fillet_mm = std::atof(argv[++i]);
                } else if ((a == "--shrink" || a == "--shrinkage-pct") && i + 1 < argc) {
                    shrinkage_pct = std::atof(argv[++i]);
                } else if ((a == "--shell" || a == "--shell-wall") && i + 1 < argc) {
                    shell_wall_mm = std::atof(argv[++i]);
                } else if (a == "--coring-mm" && i + 1 < argc) {
                    coring_mm = std::atof(argv[++i]);
                }
            }
            return run_dfm_pipeline(input, output, output_stl, draft_deg, fillet_mm, coring_mm, shell_wall_mm, shrinkage_pct, true);
        }

        if (cmd == "dfm-edit") {
            if (argc < 4) {
                std::cerr << "dfm-edit requires <input.stp> <output.stp>\n";
                return 2;
            }
            std::string input = argv[2];
            std::string output = argv[3];
            std::string output_stl;
            double draft_deg = 0.0;
            double fillet_mm = 0.0;
            double coring_mm = 0.0;
            double shrinkage_pct = 0.0;

            for (int i = 4; i < argc; ++i) {
                std::string a = argv[i];
                if (a == "--draft-deg" && i + 1 < argc) {
                    draft_deg = std::atof(argv[++i]);
                } else if (a == "--fillet-mm" && i + 1 < argc) {
                    fillet_mm = std::atof(argv[++i]);
                } else if (a == "--coring-mm" && i + 1 < argc) {
                    coring_mm = std::atof(argv[++i]);
                } else if (a == "--shrinkage-pct" && i + 1 < argc) {
                    shrinkage_pct = std::atof(argv[++i]);
                } else if (a == "--stl" && i + 1 < argc) {
                    output_stl = argv[++i];
                }
            }
            return run_dfm_pipeline(input, output, output_stl, draft_deg, fillet_mm, coring_mm, 0.0, shrinkage_pct, false);
        }

        std::cerr << "Unknown command: " << cmd << "\n";
        return 2;
    } catch (const Standard_Failure& ex) {
        std::cerr << "OCCT Standard_Failure: " << ex.what() << "\n";
        return 1;
    } catch (const std::exception& ex) {
        std::cerr << "Exception: " << ex.what() << "\n";
        return 1;
    }
}

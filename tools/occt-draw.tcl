# OCCT DRAW runs in batch mode, in a new private directory for each job.
# All names supplied to DRAW are constants. No input file is evaluated as Tcl.
pload MODELING XSDRAW STEP

proc inventory {file shape} {
    global source
    set counts [nbshapes $shape -t]
    set line {topology}
    foreach kind {SOLID SHELL FACE WIRE EDGE VERTEX} {
        if {![regexp -line [format {^ +%s +: +([0-9]+)} $kind] $counts _ count]} {
            error "Missing $kind count"
        }
        lappend line $count
    }
    puts $file $line
}

proc inspectBody {file} {
    global source
    inventory $file source
    set top [string trim [checkshape -top source]]
    set full [string trim [checkshape source -exact -short]]
    set intersect [string trim [bopcheck source 9]]
    set good "This shape seems to be valid"
    puts $file [list checks [expr {$top eq $good}] [expr {$full eq $good}] \
        [expr {$intersect eq "This shape seems to be OK."}]]
    if {![regexp {Tolerance MAX=([^ ]+)} [tolerance source] _ tol]} {error "Missing tolerance"}
    if {![regexp {Mass *: *([^ \n]+)} [vprops source 1e-9 c -full] _ volume]} {error "Missing volume"}
    if {![regexp {Mass *: *([^ \n]+)} [sprops source 1e-9 -full] _ area]} {error "Missing area"}
    puts $file [list physical $tol $volume $area]
    puts $file [linsert [bounding source -optimal -noTriangulation] 0 bounds]
}

# DRAW curves may be lines, circles, or trimmed splines. Use a chord error
# target in part coordinates instead of a fixed number of screen pixels.
proc uv {isSection u} {
    global curve
    if {$isSection} {
        cvalue curve $u outX outY outZ
        return [list [dval outX] [dval outZ]]
    }
    2dcvalue curve $u outX outY
    return [list [dval outX] [dval outY]]
}

proc traceEdge {file kind a b p q depth} {
    lassign $p x0 y0
    lassign $q x1 y1
    set arc [expr {$kind eq "section"}]
    set mid [expr {0.5*($a+$b)}]
    set m [uv $arc $mid]
    set split 0
    foreach fraction {0.5 0.25 0.75} {
        if {$fraction == 0.5} {
            lassign $m x y
        } else {
            lassign [uv $arc [expr {$a + $fraction * ($b-$a)}]] x y
        }
        set dx [expr {$x - $x0 - ($x1-$x0)*$fraction}]
        set dy [expr {$y - $y0 - ($y1-$y0)*$fraction}]
        if {$dx*$dx+$dy*$dy > 0.000025} {set split 1; break}
    }
    if {$split} {
        if {$depth >= 15} {error "Could not sample the projection to 0.005 mm"}
        traceEdge $file $kind $a $mid $p $m [expr {$depth+1}]
        traceEdge $file $kind $mid $b $m $q [expr {$depth+1}]
    } elseif {abs($x1-$x0)+abs($y1-$y0) > 1e-8} {
        puts $file [list $kind $x0 $y0 $x1 $y1]
    }
}

proc projectEdges {file kind} {
    global curve $kind
    set arc [expr {$kind eq "section"}]
    foreach edge [explode $kind E] {
        if {$arc} {mkcurve curve $edge} else {mk2dcurve curve $edge}
        bounds curve first last
        set a [dval first]
        set b [dval last]
        traceEdge $file $kind $a $b [uv $arc $a] [uv $arc $b] 0
    }
}

proc drawBody {file} {
    global source front top section
    # Dissolve coincident planes only in the drawing, never in the part.
    unifysamedom drawing source
    if {[string trim [checkshape drawing -short]] ne "This shape seems to be valid"} {
        error "Drawing simplification changed topology"
    }
    hlrin2d front drawing 0 -1 0 0 0 1
    hlrin2d top drawing 0 0 1 0 1 0
    projectEdges $file front
    projectEdges $file top
    lassign [bounding drawing -optimal -noTriangulation] x0 y0 z0 x1 y1 z1
    set cut [expr {0.5*($y0+$y1)}]
    plane middle 0 $cut 0 0 1 0
    mkface planeFace middle
    bsection section drawing planeFace
    if {![regexp {alone Vertices *: *0\y} [checksection section]]} {error "Open section"}
    puts $file [list plane $cut]
    projectEdges $file section
}

proc main {} {
    global source
    global env
    set job $env(SOLID_DRAW_JOB)
    if {$job eq "probe"} {
        box source 2 3 4
    } else {
        testreadstep input.step source
    }
    set file [open draw.txt {WRONLY CREAT EXCL}]
    if {$job eq "split"} {
        set parts [explode source So]
        puts $file [list count [llength $parts]]
        set index 0
        foreach body $parts {
            incr index
            if {[string trim [checkshape $body -short]] eq "This shape seems to be valid"} {
                testwritestep part-$index.step $body
            }
        }
    } elseif {$job eq "inspect" || $job eq "draw" || $job eq "probe"} {
        inspectBody $file
        if {$job ne "inspect"} {drawBody $file}
    } else {
        error "Unknown operation"
    }
    puts $file complete
    close $file
}
if {[catch {main} message]} {
    puts stderr "STEP inspection stopped: $message"
    exit 1
}
exit

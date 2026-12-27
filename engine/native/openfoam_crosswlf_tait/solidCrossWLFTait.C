/*---------------------------------------------------------------------------*\
  Post-processing function object. Its output fields are diagnostics.
  The constant-property solver never consumes these fields.
  Computes real 3D cell-wise Cross-WLF viscosity muCrossWLF [Pa.s],
  2-Domain Tait PVT density rhoTait [kg/m^3], and shear rate gammaDot [1/s]
  during native OpenFOAM VOF timesteps.
\*---------------------------------------------------------------------------*/

#include "solidCrossWLFTait.H"
#include "fvcGrad.H"
#include "addToRunTimeSelectionTable.H"
#include <cmath>

namespace Foam
{
namespace functionObjects
{
    defineTypeNameAndDebug(solidCrossWLFTait, 0);
    addToRunTimeSelectionTable(functionObject, solidCrossWLFTait, dictionary);
}
}

Foam::scalar Foam::functionObjects::solidCrossWLFTait::evalCrossWLF
(
    const scalar T_K,
    const scalar p_Pa,
    const scalar gammaDot
) const
{
    const scalar pPos = max(p_Pa, scalar(0));
    const scalar Tstar = D2_ + D3_*pPos;
    const scalar dT = max(T_K - Tstar, scalar(5.0));
    const scalar A2 = A2Tilde_ + D3_*pPos;
    const scalar eta0 = D1_*Foam::exp(-A1_*dT/(A2 + dT));
    const scalar gDot = max(gammaDot, scalar(1e-3));
    const scalar denom = 1.0 + Foam::pow(eta0*gDot/max(tauStar_, scalar(1.0)), 1.0 - crossN_);
    return eta0/denom;
}

Foam::scalar Foam::functionObjects::solidCrossWLFTait::evalTaitDensity
(
    const scalar T_K,
    const scalar p_Pa
) const
{
    constexpr scalar C_TAIT = 0.0894;
    const scalar pPos = max(p_Pa, scalar(0));
    const scalar Ttrans = b5_ + b6_*pPos;
    const scalar Tbar = T_K - b5_;

    scalar v0 = 0.0;
    scalar B = 1.0;
    if (T_K >= Ttrans)
    {
        v0 = b1m_ + b2m_*Tbar;
        B  = b3m_*Foam::exp(-b4m_*Tbar);
    }
    else
    {
        v0 = b1s_ + b2s_*Tbar;
        B  = b3s_*Foam::exp(-b4s_*Tbar);
    }

    const scalar specVol = max(v0*(1.0 - C_TAIT*Foam::log(1.0 + pPos/max(B, scalar(1.0)))), scalar(1e-6));
    return 1.0/specVol;
}

Foam::functionObjects::solidCrossWLFTait::solidCrossWLFTait
(
    const word& name,
    const Time& runTime,
    const dictionary& dict
)
:
    fvMeshFunctionObject(name, runTime, dict),
    alphaName_("alpha.polymer"),
    uName_("U"),
    tName_("T"),
    pName_("p_rgh"),
    // Exact CHI-MEI WONDERLOY PC-345K defaults
    crossN_(0.285),
    tauStar_(54000.0),
    D1_(2.8e11),
    D2_(398.15),
    D3_(0.0),
    A1_(26.8),
    A2Tilde_(51.6),
    b5_(403.15),
    b6_(2.6e-7),
    b1m_(9.38e-4),
    b2m_(6.1e-7),
    b3m_(1.48e8),
    b4m_(4.1e-3),
    b1s_(9.05e-4),
    b2s_(2.4e-7),
    b3s_(2.15e8),
    b4s_(3.2e-3),
    pRefPa_(45.0e6)
{
    read(dict);
    Info<< "[solidCrossWLFTait] Loaded native ARM64 Cross-WLF + 2-Domain Tait PVT plugin "
        << "(PC-345K: n=" << crossN_ << ", Tau*=" << tauStar_
        << " Pa, D1=" << D1_ << " Pa.s, b5=" << b5_ << " K)" << endl;
}

bool Foam::functionObjects::solidCrossWLFTait::read(const dictionary& dict)
{
    fvMeshFunctionObject::read(dict);

    alphaName_ = dict.getOrDefault<word>("alpha", "alpha.polymer");
    uName_     = dict.getOrDefault<word>("U", "U");
    tName_     = dict.getOrDefault<word>("T", "T");
    pName_     = dict.getOrDefault<word>("p", "p_rgh");

    crossN_  = dict.getOrDefault<scalar>("n", crossN_);
    tauStar_ = dict.getOrDefault<scalar>("TauStar", tauStar_);
    D1_      = dict.getOrDefault<scalar>("D1", D1_);
    D2_      = dict.getOrDefault<scalar>("D2", D2_);
    D3_      = dict.getOrDefault<scalar>("D3", D3_);
    A1_      = dict.getOrDefault<scalar>("A1", A1_);
    A2Tilde_ = dict.getOrDefault<scalar>("A2Tilde", A2Tilde_);

    b5_  = dict.getOrDefault<scalar>("b5", b5_);
    b6_  = dict.getOrDefault<scalar>("b6", b6_);
    b1m_ = dict.getOrDefault<scalar>("b1m", b1m_);
    b2m_ = dict.getOrDefault<scalar>("b2m", b2m_);
    b3m_ = dict.getOrDefault<scalar>("b3m", b3m_);
    b4m_ = dict.getOrDefault<scalar>("b4m", b4m_);
    b1s_ = dict.getOrDefault<scalar>("b1s", b1s_);
    b2s_ = dict.getOrDefault<scalar>("b2s", b2s_);
    b3s_ = dict.getOrDefault<scalar>("b3s", b3s_);
    b4s_ = dict.getOrDefault<scalar>("b4s", b4s_);
    pRefPa_ = dict.getOrDefault<scalar>("pRefPa", pRefPa_);

    return true;
}

bool Foam::functionObjects::solidCrossWLFTait::execute()
{
    if (!mesh_.foundObject<volVectorField>(uName_))
    {
        return true;
    }

    const volVectorField& U = mesh_.lookupObject<volVectorField>(uName_);
    const volScalarField* alphaPtr = mesh_.findObject<volScalarField>(alphaName_);
    const volScalarField* Tptr = mesh_.findObject<volScalarField>(tName_);
    const volScalarField* pptr = mesh_.findObject<volScalarField>(pName_);

    // Compute exact 3D shear rate gammaDot = sqrt(2) * |symm(grad(U))|
    tmp<volScalarField> tGammaDot
    (
        new volScalarField
        (
            IOobject
            (
                "gammaDot",
                mesh_.time().timeName(),
                mesh_,
                IOobject::NO_READ,
                IOobject::NO_WRITE
            ),
            Foam::sqrt(scalar(2.0))*Foam::mag(symm(fvc::grad(U)))
        )
    );
    const volScalarField& gammaDot = tGammaDot();

    // Create or retrieve registered 3D output fields on mesh objectRegistry
    volScalarField* muPtr = mesh_.getObjectPtr<volScalarField>("muCrossWLF");
    if (!muPtr)
    {
        muPtr = new volScalarField
        (
            IOobject
            (
                "muCrossWLF",
                mesh_.time().timeName(),
                mesh_,
                IOobject::NO_READ,
                IOobject::AUTO_WRITE
            ),
            mesh_,
            dimensionedScalar("mu", dimDynamicViscosity, scalar(180.0))
        );
        mesh_.objectRegistry::store(muPtr);
    }

    volScalarField* rhoPtr = mesh_.getObjectPtr<volScalarField>("rhoTait");
    if (!rhoPtr)
    {
        rhoPtr = new volScalarField
        (
            IOobject
            (
                "rhoTait",
                mesh_.time().timeName(),
                mesh_,
                IOobject::NO_READ,
                IOobject::AUTO_WRITE
            ),
            mesh_,
            dimensionedScalar("rho", dimDensity, scalar(1085.0))
        );
        mesh_.objectRegistry::store(rhoPtr);
    }

    scalarField& muI = muPtr->primitiveFieldRef();
    scalarField& rhoI = rhoPtr->primitiveFieldRef();
    const scalarField& gI = gammaDot.primitiveField();
    const scalarField& volI = mesh_.V();

    scalar totalVol = 0.0;
    scalar polyVol = 0.0;
    scalar muWeighted = 0.0;
    scalar rhoWeighted = 0.0;
    scalar maxT = 0.0;
    scalar maxG = 0.0;
    scalar maxP = 0.0;

    forAll(muI, celli)
    {
        const scalar a = alphaPtr ? clamp((*alphaPtr)[celli], scalar(0), scalar(1)) : scalar(1);
        const scalar Tcell = Tptr ? (*Tptr)[celli] : scalar(508.15);
        const scalar Pcell = pptr ? max((*pptr)[celli], scalar(101325.0)) : pRefPa_;
        const scalar gCell = gI[celli];

        const scalar muVal = evalCrossWLF(Tcell, Pcell, gCell);
        const scalar rhoVal = evalTaitDensity(Tcell, Pcell);

        muI[celli] = muVal;
        rhoI[celli] = rhoVal;

        const scalar dv = volI[celli];
        totalVol += dv;
        if (a > 0.05)
        {
            const scalar w = a*dv;
            polyVol += w;
            muWeighted += muVal*w;
            rhoWeighted += rhoVal*w;
            if (Tcell > maxT) maxT = Tcell;
            if (gCell > maxG) maxG = gCell;
            if (Pcell > maxP) maxP = Pcell;
        }
    }

    muPtr->correctBoundaryConditions();
    rhoPtr->correctBoundaryConditions();

    reduce(totalVol, sumOp<scalar>());
    reduce(polyVol, sumOp<scalar>());
    reduce(muWeighted, sumOp<scalar>());
    reduce(rhoWeighted, sumOp<scalar>());
    reduce(maxT, maxOp<scalar>());
    reduce(maxG, maxOp<scalar>());
    reduce(maxP, maxOp<scalar>());

    const scalar fillPct = (totalVol > SMALL) ? (100.0*polyVol/totalVol) : 0.0;
    const scalar muMean = (polyVol > SMALL) ? (muWeighted/polyVol) : evalCrossWLF(508.15, pRefPa_, 1000.0);
    const scalar rhoMean = (polyVol > SMALL) ? (rhoWeighted/polyVol) : evalTaitDensity(508.15, pRefPa_);
    if (maxT < 1.0) maxT = 508.15;

    Info<< "[solidCrossWLFTait] t=" << mesh_.time().timeName()
        << "s fill=" << fillPct << "%"
        << " mu_mean=" << muMean << " Pa.s"
        << " rho_tait=" << rhoMean << " kg/m3"
        << " Tmax=" << maxT << " K"
        << " Pmax=" << (maxP/1e6) << " MPa"
        << " gDotMax=" << maxG << " 1/s" << endl;

    return true;
}

bool Foam::functionObjects::solidCrossWLFTait::write()
{
    if (const volScalarField* muPtr = mesh_.findObject<volScalarField>("muCrossWLF"))
    {
        muPtr->write();
    }
    if (const volScalarField* rhoPtr = mesh_.findObject<volScalarField>("rhoTait"))
    {
        rhoPtr->write();
    }
    return true;
}

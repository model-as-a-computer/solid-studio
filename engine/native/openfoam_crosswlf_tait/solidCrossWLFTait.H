/*---------------------------------------------------------------------------*\
  Post-processing function object. Its output fields are diagnostics.
  The constant-property solver never consumes these fields.
  Implements CHI-MEI WONDERLOY PC-345K Cross-WLF Dynamic Viscosity mu(T,p,gDot)
  and 2-Domain Modified Tait PVT Density rho(T,p) as a runtime-loadable
  OpenFOAM fvMeshFunctionObject (`libsolidCrossWLFTait.dylib`).
\*---------------------------------------------------------------------------*/

#ifndef solidCrossWLFTait_H
#define solidCrossWLFTait_H

#include "fvMeshFunctionObject.H"
#include "volFields.H"

namespace Foam
{
namespace functionObjects
{

class solidCrossWLFTait
:
    public fvMeshFunctionObject
{
    // Field names
    word alphaName_;
    word uName_;
    word tName_;
    word pName_;

    // Cross-WLF viscosity parameters (CHI-MEI WONDERLOY PC-345K defaults)
    scalar crossN_;
    scalar tauStar_;
    scalar D1_;
    scalar D2_;
    scalar D3_;
    scalar A1_;
    scalar A2Tilde_;

    // 2-Domain Modified Tait PVT parameters (PC-345K defaults)
    scalar b5_;
    scalar b6_;
    scalar b1m_;
    scalar b2m_;
    scalar b3m_;
    scalar b4m_;
    scalar b1s_;
    scalar b2s_;
    scalar b3s_;
    scalar b4s_;

    // Reference nominal pressure offset for cavity packing evaluation [Pa]
    scalar pRefPa_;

    // Evaluate Cross-WLF viscosity [Pa.s]
    scalar evalCrossWLF(const scalar T_K, const scalar p_Pa, const scalar gammaDot) const;

    // Evaluate 2-Domain Modified Tait PVT density [kg/m^3]
    scalar evalTaitDensity(const scalar T_K, const scalar p_Pa) const;

    solidCrossWLFTait(const solidCrossWLFTait&) = delete;
    void operator=(const solidCrossWLFTait&) = delete;

public:

    TypeName("solidCrossWLFTait");

    solidCrossWLFTait
    (
        const word& name,
        const Time& runTime,
        const dictionary& dict
    );

    virtual ~solidCrossWLFTait() = default;

    virtual bool read(const dictionary& dict);
    virtual bool execute();
    virtual bool write();
};

} // End namespace functionObjects
} // End namespace Foam

#endif

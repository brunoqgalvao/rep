//! Fixed topology: N_INPUTS → N_HIDDEN (tanh) → N_OUTPUTS (tanh).
//! Weight layout (flat array): [input→hidden weights (h-major)][hidden biases]
//! [hidden→output weights (o-major)][output biases].

pub const N_INPUTS: usize = 13; // 10 v1 senses + 3-input one-hot biome sense
pub const N_HIDDEN: usize = 6;
pub const N_OUTPUTS: usize = 3;
pub const BRAIN_WEIGHTS: usize =
    N_INPUTS * N_HIDDEN + N_HIDDEN + N_HIDDEN * N_OUTPUTS + N_OUTPUTS; // 105

pub struct BrainOutputs {
    pub turn: f32,   // [-1, 1]
    pub thrust: f32, // [0, 1]
    pub bite: bool,
}

pub fn eval(weights: &[f32; BRAIN_WEIGHTS], inputs: &[f32; N_INPUTS]) -> BrainOutputs {
    let (w_ih, rest) = weights.split_at(N_INPUTS * N_HIDDEN);
    let (b_h, rest) = rest.split_at(N_HIDDEN);
    let (w_ho, b_o) = rest.split_at(N_HIDDEN * N_OUTPUTS);

    let mut hidden = [0.0f32; N_HIDDEN];
    for h in 0..N_HIDDEN {
        let mut sum = b_h[h];
        for i in 0..N_INPUTS {
            sum += w_ih[h * N_INPUTS + i] * inputs[i];
        }
        hidden[h] = sum.tanh();
    }
    let mut out = [0.0f32; N_OUTPUTS];
    for o in 0..N_OUTPUTS {
        let mut sum = b_o[o];
        for h in 0..N_HIDDEN {
            sum += w_ho[o * N_HIDDEN + h] * hidden[h];
        }
        out[o] = sum.tanh();
    }
    BrainOutputs {
        turn: out[0],
        thrust: (out[1] + 1.0) * 0.5,
        bite: out[2] > 0.5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Pcg32;

    #[test]
    fn weight_count_is_105() {
        assert_eq!(BRAIN_WEIGHTS, 105); // 13*6 + 6 + 6*3 + 3
    }

    #[test]
    fn outputs_bounded_for_arbitrary_weights() {
        let mut rng = Pcg32::new(5, 54);
        for _ in 0..200 {
            let weights: [f32; BRAIN_WEIGHTS] =
                std::array::from_fn(|_| rng.range(-100.0, 100.0));
            let inputs: [f32; N_INPUTS] = std::array::from_fn(|_| rng.range(-1.0, 1.0));
            let out = eval(&weights, &inputs);
            assert!((-1.0..=1.0).contains(&out.turn));
            assert!((0.0..=1.0).contains(&out.thrust));
        }
    }

    #[test]
    fn zero_weights_zero_drive() {
        let weights = [0.0; BRAIN_WEIGHTS];
        let inputs = [1.0; N_INPUTS];
        let out = eval(&weights, &inputs);
        assert_eq!(out.turn, 0.0);
        assert_eq!(out.thrust, 0.5); // tanh(0) mapped to [0,1]
        assert!(!out.bite);
    }
}

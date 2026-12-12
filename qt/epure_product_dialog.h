#pragma once

#include <QDialog>

class QComboBox;
class QDoubleSpinBox;
class QLabel;
class QPlainTextEdit;
class EpureProductPlot;

class EpureProductDialog final : public QDialog {
public:
  explicit EpureProductDialog(QWidget *parent = nullptr);

private:
  struct Inputs {
    QComboBox *kind = nullptr;
    QDoubleSpinBox *left = nullptr;
    QDoubleSpinBox *right = nullptr;
    QDoubleSpinBox *q = nullptr;
    QLabel *qLabel = nullptr;
    QLabel *middle = nullptr;
  };

  void updateInputVisibility(Inputs &input);
  void recalculate(bool showFormula);

  QDoubleSpinBox *length_ = nullptr;
  Inputs first_;
  Inputs second_;
  EpureProductPlot *plot_ = nullptr;
  QPlainTextEdit *result_ = nullptr;
};
